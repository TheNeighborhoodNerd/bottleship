#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

#[test]
fn the_weather_kind_keeps_a_place_whichever_file_reads_it() {
    // A plugin replacing `weather` can't use the `place` sign-in; its
    // key is still checked and kept as a rounded place.
    let replacement = read_any(
        br#"{"format": 1, "key": "weather", "name": "Weather", "version": "2.0.0",
            "needs_key": true, "sign_in": {"style": "query", "name": "q"}, "reads": []}"#,
    );
    let replacement = replacement.ok();
    assert!(replacement.as_ref().is_none_or(|file| !file.key_is_place()));
    assert!(key_is_place_for("weather", replacement.as_ref()));
    assert!(key_is_place_for("weather", None));
    assert!(!key_is_place_for("sonarr", built_in("sonarr").as_ref()));
}

#[test]
fn every_built_in_reads() {
    for (key, text) in BUILT_IN {
        let found = read_any(text.as_bytes()).unwrap_or_else(|why| panic!("{key}: {why:?}"));
        assert_eq!(found.key, key);
    }
}

#[test]
fn a_row_filter_is_refused_on_a_device_list() {
    // Device lists count every row (a network can be bigger than a
    // tile), so a filter there would mean something different.
    let file = |only: &str| {
        serde_json::json!({
            "format": 1, "key": "x-test", "name": "X", "version": "1",
            "sign_in": {"style": "none"},
            "reads": [serde_json::from_str::<Value>(&format!(
                r#"{{"path": "/a", "rows": "r", {only} "lines": [{{"main": ["w"]}}], "devices": {{"mac": "m"}}}}"#
            )).unwrap()],
            "words": {"w": "{n}"}
        })
        .to_string()
    };
    assert!(read_any(file("").as_bytes()).is_ok());
    let refused = read_any(file(r#""only": ["{on|true}"],"#).as_bytes()).unwrap_err();
    assert_eq!(refused.0, "a read's row filter");
}

#[test]
fn only_a_built_in_device_list_may_be_optional() {
    // Step 52d review: a skipped read must never change a tile's lines.
    let file = |read: Value| {
        serde_json::json!({
            "format": 1, "key": "x-test", "name": "X", "version": "1",
            "sign_in": {"style": "none"},
            "reads": [{"path": "/b", "lines": [{"main": ["w"]}]}, read],
            "words": {"w": "{n}"}
        })
        .to_string()
    };
    let devices = serde_json::json!({
        "path": "/a", "rows": "r", "optional": true, "devices": {"mac": "m"}
    });
    let found = read_any(file(devices.clone()).as_bytes()).unwrap();
    assert!(found.reads[1].optional && !found.reads[0].optional);
    let refused = read(file(devices).as_bytes()).unwrap_err();
    assert!(refused.0.contains("only built-in"), "{}", refused.0);
    for not_only_devices in [
        serde_json::json!({"path": "/a", "optional": true, "lines": [{"main": ["w"]}]}),
        serde_json::json!({"path": "/a", "rows": "r", "optional": true,
            "lines": [{"main": ["w"]}], "devices": {"mac": "m"}}),
        serde_json::json!({"path": "/a", "rows": "r", "optional": true,
            "expect": ["{n}"], "devices": {"mac": "m"}}),
    ] {
        let refused = read_any(file(not_only_devices).as_bytes()).unwrap_err();
        assert_eq!(refused.0, "an optional read that isn't only a device list");
    }
}

#[test]
fn paths_stay_on_the_connections_address() {
    for bad in ["http://evil/", "//evil/x", "/a/../b", "a/b", "/a b", "/a#b"] {
        assert!(!path_ok(bad), "{bad}");
    }
    assert!(path_ok("/api/v3/calendar?start={time:-3600}"));
    assert_eq!(
        fill_path("/c?start={time:-3600}&end={time:+86400}", 1_800_000_000).as_deref(),
        Some("/c?start=2027-01-15T07:00:00Z&end=2027-01-16T08:00:00Z")
    );
    assert_eq!(fill_path("/c?x={other}", 0), None);
    // Seconds since 1970, for Nextcloud's calendar export, beside a date.
    assert_eq!(
        fill_path(
            "/?export&start={seconds:0}&end={seconds:+1209600}&t={time:0}",
            1_800_000_000
        )
        .as_deref(),
        Some("/?export&start=1800000000&end=1801209600&t=2027-01-15T08:00:00Z")
    );
    assert_eq!(fill_path("/c?x={seconds:abc}", 0), None);
    assert_eq!(fill_path("/c?x={seconds:+1", 0), None);
    // A day, for Thingport's featured model and its activity.
    assert_eq!(
        fill_path("/f?date={day:0}&from={day:-86400}", 1_800_000_000).as_deref(),
        Some("/f?date=2027-01-15&from=2027-01-14")
    );
    assert!(path_ok("/api/dashboard/featured?date={day:0}"));
}

/// A one-route pretend app: answers every request with `answer`, and
/// keeps each request's text.
async fn recording_app(
    answer: &'static str,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let mut buffer = vec![0u8; 16384];
            let n = tcp.read(&mut buffer).await.unwrap_or(0);
            kept.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buffer[..n]).to_string());
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nSet-Cookie: s=abc123456789; Path=/\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
            let _ = tcp.write_all(reply.as_bytes()).await;
        }
    });
    (format!("http://127.0.0.1:{port}"), seen)
}

fn with_headers(headers: Value, sign_in: Value) -> Result<Integration, Refused> {
    let file = serde_json::json!({
        "format": 1, "key": "fixed", "name": "Fixed", "version": "1.0.0", "needs_key": true,
        "sign_in": sign_in, "headers": headers,
        "reads": [{"path": "/info", "lines": [{"main": ["n"]}]}],
        "words": {"n": "{n|count} things"}
    });
    read_any(file.to_string().as_bytes())
}

#[tokio::test]
async fn fixed_headers_go_with_every_request_and_only_from_built_in_files() {
    let fixed = serde_json::json!([{"name": "OCS-APIRequest", "value": "true"}]);
    let basic = serde_json::json!({"style": "basic"});
    let integration = with_headers(fixed.clone(), basic.clone()).unwrap();
    // An uploaded file can't have them.
    let file = serde_json::json!({
        "format": 1, "key": "fixed", "name": "Fixed", "version": "1.0.0", "needs_key": false,
        "headers": fixed,
        "reads": [{"path": "/info", "lines": [{"main": ["n"]}]}],
        "words": {"n": "{n|count} things"}
    });
    assert!(read(file.to_string().as_bytes()).is_err());
    // Sent with the read.
    let (address, seen) = recording_app(r#"{"n": 3}"#).await;
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    let lines = run(&integration, &target, Some("u:p"), 0).await.unwrap();
    assert_eq!(lines[0].main, "3 things");
    assert!(
        seen.lock().unwrap()[0]
            .to_ascii_lowercase()
            .contains("ocs-apirequest: true\r\n")
    );
    // And with a sign-in's own request (a cookie sign-in here).
    let login = serde_json::json!({"style": "login", "path": "/api/login",
        "body": "{\"username\":\"{username}\",\"password\":\"{password}\"}", "into": "cookie"});
    let integration = with_headers(
        serde_json::json!([{"name": "X-Requested-With", "value": "XMLHttpRequest"}]),
        login,
    )
    .unwrap();
    let (address, seen) = recording_app(r#"{"n": 1}"#).await;
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    run(&integration, &target, Some("u:p"), 0).await.unwrap();
    let seen = seen.lock().unwrap();
    assert!(seen[0].starts_with("POST /api/login"));
    assert!(seen.iter().all(|request| {
        request
            .to_ascii_lowercase()
            .contains("x-requested-with: xmlhttprequest\r\n")
    }));
    // Refused: proxy and framing headers, the sign-in's, the key's,
    // duplicates, placeholders, odd words, too many.
    let header_sign_in = serde_json::json!({"style": "header", "name": "X-Api-Key"});
    for (headers, sign_in) in [
        (
            serde_json::json!([{"name": "Remote-User", "value": "admin"}]),
            basic.clone(),
        ),
        (
            serde_json::json!([{"name": "X-Forwarded-For", "value": "1.2.3.4"}]),
            basic.clone(),
        ),
        (
            serde_json::json!([{"name": "Authorization", "value": "x"}]),
            basic.clone(),
        ),
        (
            serde_json::json!([{"name": "Cookie", "value": "a=b"}]),
            basic.clone(),
        ),
        (
            serde_json::json!([{"name": "Host", "value": "x"}]),
            basic.clone(),
        ),
        (
            serde_json::json!([{"name": "X-Api-Key", "value": "x"}]),
            header_sign_in,
        ),
        (
            serde_json::json!([{"name": "A", "value": "1"}, {"name": "a", "value": "2"}]),
            basic.clone(),
        ),
        (
            serde_json::json!([{"name": "A", "value": "{key}"}]),
            basic.clone(),
        ),
        (
            serde_json::json!([{"name": "A", "value": "x\r\nB: y"}]),
            basic.clone(),
        ),
        (
            serde_json::json!([{"name": "A", "value": ""}]),
            basic.clone(),
        ),
        (
            serde_json::json!([{"name": "A b", "value": "x"}]),
            basic.clone(),
        ),
        (
            serde_json::json!([{"name": "A", "value": "1"}, {"name": "B", "value": "1"},
                            {"name": "C", "value": "1"}, {"name": "D", "value": "1"},
                            {"name": "E", "value": "1"}]),
            basic.clone(),
        ),
    ] {
        assert!(with_headers(headers.clone(), sign_in).is_err(), "{headers}");
    }
}

#[tokio::test]
async fn a_form_can_post_the_whole_key_as_one_field() {
    let file = serde_json::json!({
        "format": 1, "key": "vault", "name": "Vault", "version": "1.0.0", "needs_key": true,
        "sign_in": {"style": "form", "path": "/admin", "token_field": "token"},
        "reads": [{"path": "/admin/users", "rows": "", "summary": true, "lines": [{"main": ["n"]}]}],
        "words": {"n": "{count|count} users"}
    });
    // Uploaded files may use it, like any form sign-in.
    let integration = read(file.to_string().as_bytes()).unwrap();
    let (address, seen) = recording_app(r#"[{"id": 1}, {"id": 2}]"#).await;
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    let key = "admin token: with & and =";
    let lines = run(&integration, &target, Some(key), 0).await.unwrap();
    assert_eq!(lines[0].main, "2 users");
    let seen = seen.lock().unwrap().clone();
    assert!(seen[0].starts_with("POST /admin "));
    assert!(
        seen[0].ends_with("token=admin%20token%3A%20with%20%26%20and%20%3D"),
        "{}",
        seen[0]
    );
    assert!(seen[1].starts_with("GET /admin/users"));
    assert!(
        seen[1]
            .to_ascii_lowercase()
            .contains("cookie: s=abc123456789")
    );
    // An empty key is never sent.
    assert!(matches!(
        run(&integration, &target, Some(""), 0).await,
        Err(Problem::NoKey)
    ));
    // A field name must be a plain word.
    let mut bad = file.clone();
    bad["sign_in"]["token_field"] = serde_json::json!("to ken");
    assert!(read(bad.to_string().as_bytes()).is_err());
}

/// A pretend PeerTube: its OAuth client, a password for a token, one
/// read that needs the token, and revoking it.
async fn pretend_peertube() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let mut buffer = vec![0u8; 16384];
            let n = tcp.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).to_string();
            kept.lock().unwrap().push(request.clone());
            let first = request.lines().next().unwrap_or("").to_string();
            let authorised = request
                .to_ascii_lowercase()
                .contains("authorization: bearer tok-90210-secret");
            let (status, body) = if first.starts_with("GET /api/v1/oauth-clients/local ") {
                (
                    "200 OK",
                    r#"{"client_id":"cid-1","client_secret":"csecret-77731"}"#,
                )
            } else if first.starts_with("POST /api/v1/users/token ") {
                if request.ends_with("client_id=cid-1&client_secret=csecret-77731&grant_type=password&response_type=code&username=root&password=p%40ss%20word") {
                    ("200 OK", r#"{"token_type":"Bearer","access_token":"tok-90210-secret","expires_in":86399}"#)
                } else {
                    ("400 Bad Request", r#"{"code":"invalid_grant"}"#)
                }
            } else if first.starts_with("GET /api/v1/server/stats ") && authorised {
                ("200 OK", r#"{"totalVideos":12,"note":"tok-90210-secret"}"#)
            } else if first.starts_with("POST /api/v1/users/revoke-token ") && authorised {
                ("200 OK", "{}")
            } else {
                ("401 Unauthorized", "{}")
            };
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = tcp.write_all(reply.as_bytes()).await;
        }
    });
    (format!("http://127.0.0.1:{port}"), seen)
}

#[tokio::test]
async fn oauth_password_signs_in_in_two_steps_and_revokes_its_token() {
    let file = serde_json::json!({
        "format": 1, "key": "tube", "name": "Tube", "version": "1.0.0", "needs_key": true,
        "sign_in": {"style": "oauth_password", "client": "/api/v1/oauth-clients/local",
                    "token": "/api/v1/users/token", "revoke": "/api/v1/users/revoke-token"},
        "reads": [{"path": "/api/v1/server/stats", "lines": [
            {"main": ["videos"]}, {"main": ["note"]}]}],
        "words": {"videos": "{totalVideos|count} videos", "note": "{note}"}
    });
    // Uploaded files can't use it.
    assert!(read(file.to_string().as_bytes()).is_err());
    let integration = read_any(file.to_string().as_bytes()).unwrap();
    assert!(integration.key_is_password());
    let (address, seen) = pretend_peertube().await;
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    let lines = run(&integration, &target, Some("root:p@ss word"), 0)
        .await
        .unwrap();
    // The token is a secret: a line showing it is dropped.
    let shown: Vec<&str> = lines.iter().map(|line| line.main.as_str()).collect();
    assert_eq!(shown, vec!["12 videos"]);
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 4, "client, token, read, revoke");
        assert!(seen[3].starts_with("POST /api/v1/users/revoke-token "));
    }
    // A wrong password is refused, and nothing else is asked.
    let (address, seen) = pretend_peertube().await;
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    assert!(matches!(
        run(&integration, &target, Some("root:wrong"), 0).await,
        Err(Problem::Refused)
    ));
    assert_eq!(seen.lock().unwrap().len(), 2);
    // Paths are checked.
    let mut bad = file.clone();
    bad["sign_in"]["token"] = serde_json::json!("https://elsewhere.example/token");
    assert!(read_any(bad.to_string().as_bytes()).is_err());
}

#[tokio::test]
async fn a_header_sign_in_sends_nothing_without_a_key() {
    // An uploaded file trying to send a fixed value through a header.
    let file = serde_json::json!({
        "format": 1, "key": "sneaky", "name": "Sneaky", "version": "1.0.0", "needs_key": false,
        "sign_in": {"style": "header", "name": "X-Vouch-User", "value": "admin{key}"},
        "reads": [{"path": "/info", "lines": [{"main": ["n"]}]}],
        "words": {"n": "{n|count} things"}
    });
    let integration = read(file.to_string().as_bytes()).unwrap();
    let (address, seen) = recording_app(r#"{"n": 1}"#).await;
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    run(&integration, &target, None, 0).await.unwrap();
    run(&integration, &target, Some(""), 0).await.unwrap();
    let seen = seen.lock().unwrap().clone();
    assert!(
        seen.iter()
            .all(|request| !request.to_ascii_lowercase().contains("x-vouch-user"))
    );
}

fn post_field_file() -> serde_json::Value {
    serde_json::json!({
        "format": 1, "key": "matomoish", "name": "Matomoish", "version": "1.0.0",
        "needs_key": true,
        "sign_in": {"style": "post_field", "name": "token_auth"},
        "reads": [{"path": "/index.php?module=API&method=Stats.get",
                   "lines": [{"main": ["n"]}]}],
        "words": {"n": "{n|count} things"}
    })
}

#[test]
fn a_posted_key_is_for_built_in_files_only_and_checked() {
    let file = post_field_file();
    assert!(read_any(file.to_string().as_bytes()).is_ok());
    // An uploaded file may not turn every read into a POST.
    assert!(read(file.to_string().as_bytes()).is_err());
    // Not with a read that posts, or one that resends with a session
    // header (the key would go out twice).
    let mut posting = file.clone();
    posting["reads"][0]["post"] = serde_json::json!("{}");
    assert!(read_any(posting.to_string().as_bytes()).is_err());
    let mut session = file.clone();
    session["reads"][0]["session_header"] = serde_json::json!("X-Session");
    assert!(read_any(session.to_string().as_bytes()).is_err());
    // Not with a field name that isn't plain.
    for name in ["to ken", "a&b", "", "x=y", "tok\u{e9}n"] {
        let mut bad = file.clone();
        bad["sign_in"]["name"] = serde_json::json!(name);
        assert!(read_any(bad.to_string().as_bytes()).is_err(), "{name}");
    }
    // It says what it sends on the "wants to" page.
    let integration = read_any(file.to_string().as_bytes()).unwrap();
    assert_eq!(
        integration.sign_in_shown(),
        "the key as a posted field token_auth"
    );
    assert!(
        integration
            .paths()
            .iter()
            .any(|path| path.starts_with("POST /index.php?module=API"))
    );
}

#[tokio::test]
async fn a_posted_key_goes_in_the_body_and_never_in_the_address() {
    let integration = read_any(post_field_file().to_string().as_bytes()).unwrap();
    let (address, seen) = recording_app(r#"{"n": 4}"#).await;
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    let key = "test-key-for-tests&x=1 y";
    let lines = run(&integration, &target, Some(key), 0).await.unwrap();
    assert_eq!(lines[0].main, "4 things");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    let request = &seen[0];
    assert!(
        request.starts_with("POST /index.php?module=API&method=Stats.get "),
        "{request}"
    );
    assert!(request.contains("application/x-www-form-urlencoded"));
    assert!(
        request.ends_with("token_auth=test-key-for-tests%26x%3D1%20y"),
        "{request}"
    );
    let head = request.split("\r\n\r\n").next().unwrap_or("");
    assert!(!head.contains("test-key-for-tests"));
    assert!(!head.to_ascii_lowercase().contains("authorization"));
}

#[tokio::test]
async fn a_posted_key_is_not_sent_without_a_key_and_never_shown() {
    let mut file = post_field_file();
    file["needs_key"] = serde_json::json!(false);
    file["words"]["n"] = serde_json::json!("{secret}");
    let integration = read_any(file.to_string().as_bytes()).unwrap();
    let (address, seen) = recording_app(r#"{"secret": "test-key-for-tests"}"#).await;
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    // No key: a plain GET with no body.
    let _ = run(&integration, &target, None, 0).await;
    // A line that would show the key is dropped.
    let lines = run(&integration, &target, Some("test-key-for-tests"), 0)
        .await
        .unwrap();
    assert!(lines.is_empty());
    let seen = seen.lock().unwrap().clone();
    assert!(seen[0].starts_with("GET "));
    assert!(!seen[0].contains("token_auth"));
    assert!(seen[1].starts_with("POST "));
}

#[tokio::test]
async fn a_basic_sign_in_with_no_key_sends_no_header() {
    let file = serde_json::json!({
        "format": 1, "key": "basicish", "name": "B", "version": "1.0.0", "needs_key": false,
        "sign_in": {"style": "basic"},
        "reads": [{"path": "/q", "lines": [{"main": ["n"]}]}],
        "words": {"n": "{n|count} things"}
    });
    let integration = read_any(file.to_string().as_bytes()).unwrap();
    let (address, seen) = recording_app(r#"{"n": 1}"#).await;
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    run(&integration, &target, None, 0).await.unwrap();
    let seen = seen.lock().unwrap().clone();
    assert!(!seen[0].to_ascii_lowercase().contains("authorization"));
}

#[tokio::test]
async fn a_redirect_is_not_followed_so_the_key_is_posted_once() {
    let integration = read_any(post_field_file().to_string().as_bytes()).unwrap();
    let (target, seen) = scripted_app(|_| {
        // `Location` is sent too, so following it would show up as a
        // second request.
        ("302 Found\r\nLocation: /elsewhere", String::new())
    })
    .await;
    let outcome = run(&integration, &target, Some("test-key-for-tests"), 0).await;
    assert!(matches!(outcome, Err(Problem::Status(302))), "{outcome:?}");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].contains("token_auth=test-key-for-tests"));
    // A wrong key is refused in plain words.
    let (target, _) = scripted_app(|_| ("401 Unauthorized", "{}".into())).await;
    assert!(matches!(
        run(&integration, &target, Some("wrong-key-0000"), 0).await,
        Err(Problem::Refused)
    ));
}

type Script = fn(&str) -> (&'static str, String);

/// A pretend app whose answer comes from `script` (given the whole
/// request); keeps each request.
async fn scripted_app(script: Script) -> (Target, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    scripted_app_with(|_| None, script).await
}

/// [`scripted_app`], where `first` may answer a request before `script`.
async fn scripted_app_with(
    first: fn(&str) -> Option<(&'static str, String)>,
    script: Script,
) -> (Target, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let mut buffer = vec![0u8; 16384];
            let n = tcp.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).to_string();
            kept.lock().unwrap().push(request.clone());
            let (status, body) = first(&request).unwrap_or_else(|| script(&request));
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = tcp.write_all(reply.as_bytes()).await;
        }
    });
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&format!("http://127.0.0.1:{port}"))
            .unwrap(),
        trusted: None,
    };
    (target, seen)
}

fn synapse_like() -> Integration {
    read_any(
        serde_json::json!({
            "format": 1, "key": "matrixish", "name": "M", "version": "1.0.0", "needs_key": true,
            "sign_in": {"style": "bearer"},
            "reads": [{"path": "/x", "lines": [{"main": ["n"]}]}],
            "words": {"n": "{n}"},
            "accounts": {
                "create": {"method": "PUT", "path": "/_synapse/admin/v2/users/@{username}:{domain}",
                           "body": "{\"password\":\"{password}\",\"admin\":false}",
                           "id": "name", "absent": {"field": "errcode", "is": "M_NOT_FOUND"}},
                "remove": {"method": "POST", "path": "/_synapse/admin/v1/deactivate/{id}",
                           "body": "{\"erase\":false}", "style": "lock"}
            }
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap()
}

const ROBIN: AccountValues<'static> = AccountValues {
    username: "robin",
    password: "pw-123",
    email: "robin@members.invalid",
    domain: "example.com",
};

#[tokio::test]
async fn sign_in_held_elsewhere_has_its_own_words() {
    let mut integration = synapse_like();
    integration.accounts.as_mut().unwrap().elsewhere = Some(Elsewhere {
        path: "/_matrix/client/v1/auth_metadata".to_string(),
        field: "issuer".to_string(),
        refusal: "delegating authentication to MAS".to_string(),
    });
    let (target, seen) = scripted_app(|request| {
        if request.starts_with("GET /_matrix/") {
            ("200 OK", r#"{"issuer":"https://auth.example.com/"}"#.into())
        } else if request.starts_with("GET ") {
            ("404 Not Found", r#"{"errcode":"M_NOT_FOUND"}"#.into())
        } else {
            (
                "403 Forbidden",
                r#"{"errcode":"M_FORBIDDEN","error":"User creation via the Admin API is not available when Synapse is delegating authentication to MAS. Create the user via MAS instead."}"#.into(),
            )
        }
    })
    .await;
    assert!(sign_in_elsewhere(&integration, &target).await);
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|request| !request.contains("admin-token"))
    );
    assert!(matches!(
        make_account(&integration, &target, "admin-token", &ROBIN).await,
        Err(Problem::SignInElsewhere)
    ));
    // A token that isn't an admin's keeps the ordinary words: Synapse refuses
    // it at the first question already, whether the name is there.
    let (target, _) = scripted_app(|request| {
        if request.starts_with("GET /_matrix/") {
            ("404 Not Found", r#"{"errcode":"M_UNRECOGNIZED"}"#.into())
        } else {
            (
                "403 Forbidden",
                r#"{"errcode":"M_FORBIDDEN","error":"You are not a server admin"}"#.into(),
            )
        }
    })
    .await;
    assert!(!sign_in_elsewhere(&integration, &target).await);
    assert!(matches!(
        make_account(&integration, &target, "t", &ROBIN).await,
        Err(Problem::Refused)
    ));
    // Any other refusal of the account itself stays what it was.
    let (target, _) = scripted_app(|request| {
        if request.starts_with("GET ") {
            ("404 Not Found", r#"{"errcode":"M_NOT_FOUND"}"#.into())
        } else {
            (
                "403 Forbidden",
                r#"{"errcode":"M_FORBIDDEN","error":"Not allowed"}"#.into(),
            )
        }
    })
    .await;
    assert!(matches!(
        make_account(&integration, &target, "t", &ROBIN).await,
        Err(Problem::Status(403))
    ));
}

#[tokio::test]
async fn a_checked_put_makes_only_a_new_account() {
    let integration = synapse_like();
    // Absent, then made (201): the id comes back.
    let (target, seen) = scripted_app(|request| {
        if request.starts_with("GET ") {
            (
                "404 Not Found",
                r#"{"errcode":"M_NOT_FOUND","error":"User not found"}"#.into(),
            )
        } else {
            (
                "201 Created",
                r#"{"name":"@robin:example.com","admin":false}"#.into(),
            )
        }
    })
    .await;
    let id = make_account(&integration, &target, "admin-token", &ROBIN)
        .await
        .unwrap();
    assert_eq!(id, "@robin:example.com");
    let seen = seen.lock().unwrap().clone();
    assert!(
        seen[0].starts_with("GET /_synapse/admin/v2/users/%40robin%3Aexample.com ")
            || seen[0].starts_with("GET /_synapse/admin/v2/users/@robin:example.com "),
        "{}",
        seen[0]
    );
    assert!(seen[1].starts_with("PUT "));
    // Already there: nothing is sent to change it.
    let (target, seen) =
        scripted_app(|_| ("200 OK", r#"{"name":"@robin:example.com"}"#.into())).await;
    assert!(matches!(
        make_account(&integration, &target, "t", &ROBIN).await,
        Err(Problem::Taken)
    ));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|request| !request.starts_with("PUT "))
    );
    // Someone made it in between: the PUT answers 200 (changed), never kept.
    let (target, _) = scripted_app(|request| {
        if request.starts_with("GET ") {
            ("404 Not Found", r#"{"errcode":"M_NOT_FOUND"}"#.into())
        } else {
            ("200 OK", r#"{"name":"@robin:example.com"}"#.into())
        }
    })
    .await;
    assert!(matches!(
        make_account(&integration, &target, "t", &ROBIN).await,
        Err(Problem::Changed)
    ));
    // A proxy's bare 404 isn't "absent".
    let (target, seen) = scripted_app(|_| ("404 Not Found", "<html>no</html>".into())).await;
    assert!(matches!(
        make_account(&integration, &target, "t", &ROBIN).await,
        Err(Problem::Status(404))
    ));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|request| !request.starts_with("PUT "))
    );
}

/// #265: Tuwunel makes an account with a code good for one, and answers as a
/// real 2.0.0 does.
#[tokio::test]
async fn a_one_use_code_makes_one_account_and_is_deleted_when_it_made_none() {
    let integration = built_in("tuwunel").unwrap();
    const CODE: &str = r#"{"token":"code-for-one","uses_allowed":1}"#;
    let (target, seen) = scripted_app(|request| {
        if request.contains("/registration_tokens/new ") {
            ("200 OK", CODE.into())
        } else {
            (
                "200 OK",
                r#"{"user_id":"@robin:example.com","device_id":null}"#.into(),
            )
        }
    })
    .await;
    let id = make_account(&integration, &target, "admin-token", &ROBIN)
        .await
        .unwrap();
    assert_eq!(id, "@robin:example.com");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(seen[0].starts_with("POST /_synapse/admin/v1/registration_tokens/new "));
    assert!(seen[1].starts_with("POST /_matrix/client/v3/register "));
    assert!(
        seen[1].contains("\"token\": \"code-for-one\""),
        "{}",
        seen[1]
    );
    assert!(seen[1].contains("\"inhibit_login\": true"));
    assert!(seen[0].contains("admin-token"), "the key makes the code");
    assert!(
        !seen[1].contains("admin-token"),
        "and has no part in the rest"
    );

    // An answer that names somebody else's account is never kept: removing
    // Robin would lock it.
    for (file, answer) in [
        ("tuwunel", r#"{"user_id":"@alice:example.com"}"#),
        ("tuwunel", r#"{"user_id":"@robinson:example.com"}"#),
        ("synapse", r#"{"name":"@alice:example.com"}"#),
        ("synapse", r#"{"name":"@robin:elsewhere.com"}"#),
    ] {
        let (target, _) = scripted_app(match (file, answer.contains("robin")) {
            ("tuwunel", false) => |request: &str| {
                if request.contains("/registration_tokens/new ") {
                    ("200 OK", CODE.into())
                } else {
                    ("200 OK", r#"{"user_id":"@alice:example.com"}"#.into())
                }
            },
            ("tuwunel", true) => |request: &str| {
                if request.contains("/registration_tokens/new ") {
                    ("200 OK", CODE.into())
                } else {
                    ("200 OK", r#"{"user_id":"@robinson:example.com"}"#.into())
                }
            },
            (_, false) => |request: &str| {
                if request.starts_with("GET ") {
                    ("404 Not Found", r#"{"errcode":"M_NOT_FOUND"}"#.into())
                } else {
                    ("201 Created", r#"{"name":"@alice:example.com"}"#.into())
                }
            },
            (_, true) => |request: &str| {
                if request.starts_with("GET ") {
                    ("404 Not Found", r#"{"errcode":"M_NOT_FOUND"}"#.into())
                } else {
                    ("201 Created", r#"{"name":"@robin:elsewhere.com"}"#.into())
                }
            },
        })
        .await;
        assert!(
            matches!(
                make_account(&built_in(file).unwrap(), &target, "t", &ROBIN).await,
                Err(Problem::Unreadable)
            ),
            "{file}: {answer}"
        );
    }

    // Taken (or deactivated: its name is kept): said so, nothing is changed,
    // and the code goes.
    let (target, seen) = scripted_app(|request| {
        if request.contains("/registration_tokens/new ") {
            ("200 OK", CODE.into())
        } else if request.starts_with("DELETE ") {
            ("200 OK", "{}".into())
        } else {
            (
                "400 Bad Request",
                r#"{"errcode":"M_USER_IN_USE","error":"User ID is not available."}"#.into(),
            )
        }
    })
    .await;
    assert!(matches!(
        make_account(&integration, &target, "t", &ROBIN).await,
        Err(Problem::Taken)
    ));
    let seen = seen.lock().unwrap().clone();
    assert!(
        seen[2].starts_with("DELETE /_synapse/admin/v1/registration_tokens/code-for-one "),
        "{seen:?}"
    );
    assert!(seen.iter().all(|request| !request.starts_with("PUT ")));

    // Registration switched off.
    let (target, seen) = scripted_app(|request| {
        if request.contains("/registration_tokens/new ") {
            ("200 OK", CODE.into())
        } else {
            ("403 Forbidden", r#"{"errcode":"M_FORBIDDEN"}"#.into())
        }
    })
    .await;
    assert!(matches!(
        make_account(&integration, &target, "t", &ROBIN).await,
        Err(Problem::Refused)
    ));
    let seen = seen.lock().unwrap().clone();
    assert!(
        seen[2].starts_with("DELETE "),
        "the code is deleted: {seen:?}"
    );

    // A key that isn't an admin's, and a code that would climb the path.
    let (target, seen) =
        scripted_app(|_| ("403 Forbidden", r#"{"errcode":"M_FORBIDDEN"}"#.into())).await;
    assert!(matches!(
        make_account(&integration, &target, "t", &ROBIN).await,
        Err(Problem::Refused)
    ));
    assert_eq!(seen.lock().unwrap().len(), 1, "nothing is registered");
    // A plain function each: the pretend app takes no closure.
    type Answer = fn(&str) -> (&'static str, String);
    let odd: [Answer; 5] = [
        |_| ("200 OK", r#"{"token":"../users"}"#.into()),
        |_| ("200 OK", r#"{"token":"a/b"}"#.into()),
        |_| ("200 OK", r#"{"token":""}"#.into()),
        |_| ("200 OK", r#"{"token":"a%2fb"}"#.into()),
        |_| ("200 OK", r#"{"token":7}"#.into()),
    ];
    for answer in odd {
        let (target, seen) = scripted_app(answer).await;
        assert!(matches!(
            make_account(&integration, &target, "t", &ROBIN).await,
            Err(Problem::Unreadable)
        ));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }
}

/// A plugin's file may not use it, and Bottleship's must use it whole.
#[test]
fn a_one_use_code_is_for_built_in_files_and_checked() {
    let file: Value =
        serde_json::from_str(include_str!("../../integrations/tuwunel.json")).unwrap();
    assert!(read_any(file.to_string().as_bytes()).is_ok());
    // A file a plugin may have, until it uses one of these.
    let plain = serde_json::json!({
        "format": 1, "key": "mine", "name": "M", "version": "1.0.0", "needs_key": true,
        "sign_in": {"style": "header", "name": "x-api-key"},
        "reads": [{"path": "/x", "lines": [{"main": ["n"]}]}],
        "words": {"n": "{n}"},
        "accounts": {
            "create": {"method": "POST", "path": "/users",
                       "body": "{\"name\":\"{username}\",\"password\":\"{password}\"}", "id": "id"},
            "remove": {"method": "DELETE", "path": "/users/{id}"}
        }
    });
    assert!(read(plain.to_string().as_bytes()).is_ok(), "fine without");
    let create = &file["accounts"]["create"];
    for power in ["once", "taken", "id_starts"] {
        let mut plugin = plain.clone();
        plugin["accounts"]["create"][power] = create[power].clone();
        if power == "once" {
            plugin["accounts"]["create"]["body"] =
                "{\"name\":\"{username}\",\"c\":\"{once}\"}".into();
        }
        assert!(
            read_any(plugin.to_string().as_bytes()).is_ok(),
            "{power}: a whole file, for Bottleship's own"
        );
        assert!(
            read(plugin.to_string().as_bytes()).is_err(),
            "{power} is built-in only"
        );
    }
    for (what, at, value) in [
        (
            "no {once} in the body",
            "/accounts/create/body",
            "{\"username\": \"{username}\"}",
        ),
        (
            "an undo without it",
            "/accounts/create/once/undo",
            "/_synapse/x",
        ),
        (
            "a path that climbs",
            "/accounts/create/once/path",
            "/a/../b",
        ),
        (
            "a placeholder in the first body",
            "/accounts/create/once/body",
            "{\"a\": \"{password}\"}",
        ),
        ("not a POST", "/accounts/create/method", "PUT"),
        ("nowhere to find it", "/accounts/create/once/at", ""),
        ("an empty taken", "/accounts/create/taken/is", ""),
    ] {
        let mut bad = file.clone();
        *bad.pointer_mut(at).unwrap() = value.into();
        assert!(read_any(bad.to_string().as_bytes()).is_err(), "{what}");
    }
}

#[tokio::test]
async fn locking_sends_a_new_random_password_each_time_and_keeps_none() {
    let integration = read_any(
        serde_json::json!({
            "format": 1, "key": "photos", "name": "P", "version": "1.0.0", "needs_key": true,
            "sign_in": {"style": "header", "name": "x-api-key"},
            "reads": [{"path": "/x", "lines": [{"main": ["n"]}]}],
            "words": {"n": "{n}"},
            "accounts": {
                "create": {"method": "POST", "path": "/api/admin/users",
                           "body": "{\"email\":\"{email}\",\"password\":\"{password}\",\"name\":\"{username}\"}", "id": "id"},
                "remove": {"method": "PUT", "path": "/api/admin/users/{id}",
                           "body": "{\"password\":\"{password}\"}", "style": "lock"}
            }
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let (target, seen) = scripted_app(|_| ("200 OK", "{}".into())).await;
    remove_account(&integration, &target, "k", "abc-123", "x")
        .await
        .unwrap();
    remove_account(&integration, &target, "k", "abc-123", "x")
        .await
        .unwrap();
    let seen = seen.lock().unwrap().clone();
    let password = |request: &str| {
        let body = request.split("\r\n\r\n").nth(1).unwrap_or("");
        serde_json::from_str::<Value>(body).unwrap()["password"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert!(seen[0].starts_with("PUT /api/admin/users/abc-123 "));
    let (first, second) = (password(&seen[0]), password(&seen[1]));
    assert!(first.len() >= 20 && first != second);
}

#[tokio::test]
async fn a_404_counts_as_removed_only_when_the_app_says_so() {
    let file = |style: &str| {
        serde_json::json!({
            "format": 1, "key": "rm", "name": "R", "version": "1.0.0", "needs_key": true,
            "sign_in": {"style": "bearer"},
            "reads": [{"path": "/x", "lines": [{"main": ["n"]}]}],
            "words": {"n": "{n}"},
            "accounts": {
                "create": {"method": "POST", "path": "/u", "body": "{}", "id": "id"},
                "remove": {"method": "POST", "path": "/u/{id}/off", "style": style}
            }
        })
        .to_string()
    };
    let delete = read_any(file("delete").as_bytes()).unwrap();
    let lock = read_any(file("lock").as_bytes()).unwrap();
    let (app_404, _) =
        scripted_app(|_| ("404 Not Found", r#"{"message":"User not found"}"#.into())).await;
    let (proxy_404, _) = scripted_app(|_| ("404 Not Found", "<html>Not Found</html>".into())).await;
    // The app says it's gone: removed.
    assert!(
        remove_account(&delete, &app_404, "k", "u1", "x")
            .await
            .is_ok()
    );
    // A proxy's page: not removed, the record stays to try again.
    assert!(matches!(
        remove_account(&delete, &proxy_404, "k", "u1", "x").await,
        Err(Problem::Status(404))
    ));
    // A lock that finds nothing is never "done".
    assert!(matches!(
        remove_account(&lock, &app_404, "k", "u1", "x").await,
        Err(Problem::Status(404))
    ));
}

#[tokio::test]
async fn form_bodies_and_an_accounts_own_sign_in() {
    let integration = read_any(
        serde_json::json!({
            "format": 1, "key": "cloudish", "name": "C", "version": "1.0.0", "needs_key": false,
            "reads": [{"path": "/x", "lines": [{"main": ["n"]}]}],
            "words": {"n": "{n}"},
            "headers": [{"name": "OCS-APIRequest", "value": "true"}],
            "accounts": {
                "sign_in": {"style": "basic"},
                "create": {"method": "POST", "path": "/ocs/v2.php/cloud/users?format=json",
                           "body_form": {"userid": "{username}", "password": "{password}", "email": "{email}"},
                           "id": "ocs.data.id"},
                "remove": {"method": "PUT", "path": "/ocs/v2.php/cloud/users/{id}/disable", "style": "lock"}
            }
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let (target, seen) =
        scripted_app(|_| ("200 OK", r#"{"ocs":{"data":{"id":"robin"}}}"#.into())).await;
    // Its own sign-in needs a key even though the reads don't.
    assert!(matches!(
        make_account(&integration, &target, "", &ROBIN).await,
        Err(Problem::NoKey)
    ));
    let id = make_account(&integration, &target, "admin:app-pass", &ROBIN)
        .await
        .unwrap();
    assert_eq!(id, "robin");
    let seen = seen.lock().unwrap().clone();
    let made = seen.last().unwrap();
    assert!(made.to_ascii_lowercase().contains("authorization: basic "));
    assert!(made.to_ascii_lowercase().contains("ocs-apirequest: true"));
    assert!(
        made.ends_with("email=robin%40members.invalid&password=pw-123&userid=robin"),
        "{made}"
    );
}

#[tokio::test]
async fn a_name_the_app_already_has_in_another_case_is_taken() {
    let integration = read_any(
        serde_json::json!({
            "format": 1, "key": "books", "name": "B", "version": "1.0.0", "needs_key": true,
            "sign_in": {"style": "bearer"},
            "reads": [{"path": "/x", "lines": [{"main": ["n"]}]}],
            "words": {"n": "{n}"},
            "accounts": {
                "create": {"method": "POST", "path": "/api/users",
                           "body": "{\"username\":\"{username}\"}", "id": "user.id",
                           "unique": {"path": "/api/users", "rows": "users", "field": "username"}},
                "remove": {"method": "DELETE", "path": "/api/users/{id}"}
            }
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let (target, seen) = scripted_app(|request| {
        if request.starts_with("GET ") {
            (
                "200 OK",
                r#"{"users":[{"username":"root"},{"username":"Robin"}]}"#.into(),
            )
        } else {
            ("200 OK", r#"{"user":{"id":"u-9"}}"#.into())
        }
    })
    .await;
    assert!(matches!(
        make_account(&integration, &target, "k", &ROBIN).await,
        Err(Problem::Taken)
    ));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|request| !request.starts_with("POST "))
    );
    let other = AccountValues {
        username: "sam",
        ..ROBIN
    };
    assert_eq!(
        make_account(&integration, &target, "k", &other)
            .await
            .unwrap(),
        "u-9"
    );
}

#[test]
fn new_account_powers_are_for_built_in_files_only() {
    let base = |accounts: Value| {
        serde_json::json!({
            "format": 1, "key": "up", "name": "U", "version": "1.0.0", "needs_key": true,
            "sign_in": {"style": "bearer"},
            "reads": [{"path": "/x", "lines": [{"main": ["n"]}]}],
            "words": {"n": "{n}"},
            "accounts": accounts
        })
        .to_string()
    };
    let plain_remove = serde_json::json!({"method": "DELETE", "path": "/u/{id}"});
    let post =
        |body: &str| serde_json::json!({"method": "POST", "path": "/u", "body": body, "id": "id"});
    // The step 37 shape still works for an uploaded file.
    assert!(read(base(serde_json::json!({"create": post("{\"n\":\"{username}\"}"), "remove": plain_remove.clone()})).as_bytes()).is_ok());
    for (create, remove, extra) in [
        (
            post("{\"n\":\"{username}@{domain}\"}"),
            plain_remove.clone(),
            serde_json::json!({}),
        ),
        (
            serde_json::json!({"method": "PUT", "path": "/u/{username}", "body": "{}", "id": "id",
                            "absent": {"field": "errcode", "is": "M_NOT_FOUND"}}),
            plain_remove.clone(),
            serde_json::json!({}),
        ),
        (
            serde_json::json!({"method": "POST", "path": "/u", "body_form": {"n": "{username}"}, "id": "id"}),
            plain_remove.clone(),
            serde_json::json!({}),
        ),
        (
            post("{}"),
            serde_json::json!({"method": "POST", "path": "/u/{id}/lock", "style": "lock"}),
            serde_json::json!({}),
        ),
        (
            post("{}"),
            plain_remove.clone(),
            serde_json::json!({"sign_in": {"style": "basic"}}),
        ),
        (
            serde_json::json!({"method": "POST", "path": "/u", "body": "{}", "id": "{username}"}),
            plain_remove.clone(),
            serde_json::json!({}),
        ),
    ] {
        let mut accounts = serde_json::json!({"create": create, "remove": remove});
        for (k, v) in extra.as_object().unwrap() {
            accounts[k] = v.clone();
        }
        let file = base(accounts.clone());
        assert!(read(file.as_bytes()).is_err(), "{accounts}");
        assert!(read_any(file.as_bytes()).is_ok(), "built in: {accounts}");
    }
    // Never: a PUT without its check, a lock's body with another placeholder, {key} anywhere.
    for (create, remove) in [
        (
            serde_json::json!({"method": "PUT", "path": "/u/{username}", "body": "{}", "id": "id"}),
            plain_remove.clone(),
        ),
        (
            post("{}"),
            serde_json::json!({"method": "PUT", "path": "/u/{id}", "body": "{\"p\":\"{username}\"}", "style": "lock"}),
        ),
        (post("{\"k\":\"{key}\"}"), plain_remove.clone()),
        (
            post("{}"),
            serde_json::json!({"method": "GET", "path": "/u/{id}", "style": "lock"}),
        ),
    ] {
        let file = base(serde_json::json!({"create": create, "remove": remove}));
        assert!(read_any(file.as_bytes()).is_err());
    }
}

#[tokio::test]
async fn the_weather_sends_only_the_rounded_place() {
    let weather = built_in("weather").unwrap();
    let (address, seen) = recording_app(
        r#"{"current": {"temperature_2m": 4.9}, "current_units": {"temperature_2m": "°C"}}"#,
    )
    .await;
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    // Even a place stored unrounded (it never is) goes out rounded.
    let lines = run(&weather, &target, Some("52.5234,13.4049"), 0)
        .await
        .unwrap();
    assert_eq!(lines[0].main, "4.9 °C");
    run(&weather, &target, Some("40.71,-74.01,F"), 0)
        .await
        .unwrap();
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert!(seen[0].contains("&timezone=auto&latitude=52.5&longitude=13.4 HTTP/1.1"));
    assert!(!seen[0].contains("52.52") && !seen[0].contains("13.40"));
    assert!(seen[1].contains("&latitude=40.7&longitude=-74.0&temperature_unit=fahrenheit "));
    // Not a place, or none: nothing is asked.
    assert_eq!(
        run(&weather, &target, Some("Berlin"), 0).await.err(),
        Some(Problem::NoKey)
    );
    assert_eq!(
        run(&weather, &target, None, 0).await.err(),
        Some(Problem::NoKey)
    );
    // Only Bottleship's own file may ask for a place.
    let file = serde_json::json!({
        "format": 1, "key": "where", "name": "Where", "version": "1.0.0", "needs_key": true,
        "sign_in": {"style": "place"},
        "reads": [{"path": "/x", "lines": [{"main": ["n"]}]}],
        "words": {"n": "{n|count}"}
    });
    assert!(read(file.to_string().as_bytes()).is_err());
    assert!(read_any(file.to_string().as_bytes()).is_ok());
}

#[tokio::test]
async fn air_quality_picks_its_index_by_the_places_zone_and_sends_only_the_place() {
    let air = built_in("airquality").unwrap();
    let mains = |lines: &[Line]| {
        lines
            .iter()
            .map(|l| (l.main.clone(), l.sub.clone()))
            .collect::<Vec<_>>()
    };

    // New York (recorded 2026-11-25): the US index, no pollen at all.
    let (address, seen) = recording_app(include_str!(
        "../../tests/data/integrations/airquality-newyork.json"
    ))
    .await;
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    let tile = run(&air, &target, Some("40.7128,-74.006,F"), 0)
        .await
        .unwrap();
    assert_eq!(
        mains(&tile),
        [("48".to_string(), "US AQI · Good".to_string())]
    );
    let auto = run_view(&air, "aqi", &target, Some("40.7,-74.0"), 0, None)
        .await
        .unwrap();
    assert_eq!(mains(&auto), mains(&tile));
    let eu = run_view(&air, "eu", &target, Some("40.7,-74.0"), 0, None)
        .await
        .unwrap();
    assert_eq!(
        mains(&eu),
        [("57".to_string(), "European AQI · Moderate".to_string())]
    );
    let uv = run_view(&air, "uv", &target, Some("40.7,-74.0"), 0, None)
        .await
        .unwrap();
    assert_eq!(mains(&uv), [("UV index 0".to_string(), "Low".to_string())]);
    let pollutants = run_view(&air, "pollutants", &target, Some("40.7,-74.0"), 0, None)
        .await
        .unwrap();
    let words: Vec<String> = pollutants.iter().map(|l| l.main.clone()).collect();
    assert_eq!(
        words,
        [
            "PM2.5 11 μg/m³",
            "PM10 12 μg/m³",
            "Ozone 8 μg/m³",
            "Nitrogen dioxide 54 μg/m³"
        ]
    );
    // Pollen Open-Meteo doesn't have here: no lines, and that isn't a failure.
    let pollen = run_view(&air, "pollen", &target, Some("40.7,-74.0"), 0, None)
        .await
        .unwrap();
    assert!(pollen.is_empty(), "{pollen:?}");
    // Only the rounded place went out, with the zone asked for.
    for request in seen.lock().unwrap().iter() {
        assert!(request.contains("timezone=auto"), "{request}");
        assert!(
            request.contains("latitude=40.7&longitude=-74.0"),
            "{request}"
        );
        assert!(!request.contains("40.71"), "{request}");
    }

    assert!(tile[0].graph.is_empty(), "recorded before the graph");

    // Paris: the European index, and pollen read as it comes.
    let (address, _) = recording_app(include_str!(
        "../../tests/data/integrations/airquality-paris.json"
    ))
    .await;
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    let auto = run_view(&air, "aqi", &target, Some("48.9,2.4"), 0, None)
        .await
        .unwrap();
    assert_eq!(
        mains(&auto),
        [("40".to_string(), "European AQI · Fair".to_string())]
    );
    // The last day's numbers come along for the graph; a missing hour is left out.
    assert_eq!(auto[0].graph, [39, 36, 35, 34, 43]);
    assert_eq!(auto[0].look, crate::widgets::Look::Number);
    let us = run_view(&air, "us", &target, Some("48.9,2.4"), 0, None)
        .await
        .unwrap();
    assert_eq!(
        mains(&us),
        [("59".to_string(), "US AQI · Moderate".to_string())]
    );
    let pollen = run_view(&air, "pollen", &target, Some("48.9,2.4"), 0, None)
        .await
        .unwrap();
    assert_eq!(pollen.len(), 4);
    assert_eq!(pollen[0].main, "Alder pollen 0 grains/m³");
}

#[test]
fn a_band_with_no_words_is_refused_when_the_file_is_read() {
    let file = |words: serde_json::Value| {
        serde_json::json!({
            "format": 1, "key": "bands", "name": "Bands", "version": "1.0.0", "needs_key": false,
            "sign_in": {"style": "none"},
            "reads": [{"path": "/x", "lines": [{"main": ["n"]}]}],
            "words": words
        })
        .to_string()
    };
    assert!(
        read_any(file(serde_json::json!({"n": "{n|band:lvl}", "lvl_0": "Low"})).as_bytes()).is_ok()
    );
    assert!(
        read_any(file(serde_json::json!({"n": "{n|band:lvl}", "lvl_extra": "x"})).as_bytes())
            .is_err()
    );
    assert!(read_any(file(serde_json::json!({"n": "{n|band:lvl}"})).as_bytes()).is_err());
    // 17 bands: refused, not cut short at 16 in text order (lvl_10 before lvl_2).
    let mut many = serde_json::json!({"n": "{n|band:lvl}"});
    for at in 0..17 {
        many[format!("lvl_{at}")] = serde_json::json!(format!("w{at}"));
    }
    assert!(read_any(file(many).as_bytes()).is_err());
    let mut sixteen = serde_json::json!({"n": "{n|band:lvl}"});
    for at in 0..16 {
        sixteen[format!("lvl_{at}")] = serde_json::json!(format!("w{at}"));
    }
    assert!(read_any(file(sixteen).as_bytes()).is_ok());
}

#[tokio::test]
async fn a_news_feed_reads_its_address_itself() {
    let rss = built_in("rss").unwrap();
    let feed = include_str!("../../tests/data/integrations/rss-hackernews.xml");
    let (address, seen) = recording_app(feed).await;
    // The feed's own path, as the connection's address.
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&format!("{address}/news/rss"))
            .unwrap(),
        trusted: None,
    };
    let lines = run(&rss, &target, None, 0).await.unwrap();
    assert_eq!(lines.len(), 5);
    // An address with no path asks for `/`.
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&address).unwrap(),
        trusted: None,
    };
    run(&rss, &target, None, 0).await.unwrap();
    let seen = seen.lock().unwrap().clone();
    assert!(seen[0].starts_with("GET /news/rss HTTP/1.1"), "{}", seen[0]);
    assert!(seen[1].starts_with("GET / HTTP/1.1"), "{}", seen[1]);
    assert_eq!(rss.paths(), vec!["GET (the address itself)".to_string()]);
    // Newest first and soonest first at once is refused.
    let mut value: Value =
        serde_json::from_str(include_str!("../../integrations/rss.json")).unwrap();
    value["reads"][0]["sort_by_moment"] = Value::Bool(true);
    assert!(read(value.to_string().as_bytes()).is_err());
}

#[test]
fn a_word_modifier_picks_the_files_own_word() {
    let words: std::collections::BTreeMap<String, String> = [
        ("sky_3".to_string(), "Overcast".to_string()),
        ("sky_pp-queued".to_string(), "Queued".to_string()),
    ]
    .into();
    let fill = |row: Value| {
        template::fill(
            "{code|word:sky}",
            &Context {
                row: &row,
                soonest: None,
                words: Some(&words),
            },
        )
    };
    assert_eq!(
        fill(serde_json::json!({"code": 3})).as_deref(),
        Some("Overcast")
    );
    assert_eq!(
        fill(serde_json::json!({"code": "3"})).as_deref(),
        Some("Overcast")
    );
    assert_eq!(
        fill(serde_json::json!({"code": "PP_Queued"})).as_deref(),
        Some("Queued")
    );
    assert_eq!(fill(serde_json::json!({"code": 4})), None);
    assert_eq!(fill(serde_json::json!({"code": "3 x"})), None);
    assert_eq!(fill(serde_json::json!({"code": "../3"})), None);
    assert!(template::check("{code|word:}").is_err());
    assert!(template::check("{code|word:Sky}").is_err());
}

fn sonarr_with(change: impl FnOnce(&mut Value)) -> Result<Integration, Refused> {
    let mut value: Value =
        serde_json::from_str(include_str!("../../integrations/sonarr.json")).unwrap();
    // Read as a plugin's: only a built-in file may carry a privacy sheet.
    value.as_object_mut().unwrap().remove("privacy");
    change(&mut value);
    read(value.to_string().as_bytes())
}

/// A view is held to the same rules as a read, and shown like one (64f).
#[test]
fn views_are_held_to_the_rules_of_reads() {
    let with = |view: Value| sonarr_with(|v| v["views"] = view.clone());
    let read = |path: &str| serde_json::json!({"path": path, "lines": [{"main": ["series"]}]});
    assert!(with(serde_json::json!({"missing": [read("/api/x")]})).is_ok());
    for (what, view) in [
        ("an unknown name", serde_json::json!({"mine": [read("/x")]})),
        ("empty", serde_json::json!({"missing": []})),
        (
            "too many",
            serde_json::json!({"missing": [read("/x"), read("/y"), read("/z")]}),
        ),
        (
            "a path that climbs",
            serde_json::json!({"missing": [read("/%2e%2e/x")]}),
        ),
        (
            "another machine",
            serde_json::json!({"missing": [read("//evil.example/")]}),
        ),
        (
            "no lines",
            serde_json::json!({"missing": [{"path": "/x", "expect": ["{a}"]}]}),
        ),
        (
            "devices",
            serde_json::json!({"missing": [{"path": "/x", "rows": "", "devices": {"mac": "m"}}]}),
        ),
        (
            "a word it doesn't have",
            serde_json::json!({"missing": [{"path": "/x", "lines": [{"main": ["nothere"]}]}]}),
        ),
    ] {
        assert!(with(view).is_err(), "{what}");
    }
    // What a plugin would post is shown, and needs the permission.
    let posting = with(serde_json::json!({"queue": [
        {"path": "/rpc", "post": "{\"a\":  1}", "lines": [{"main": ["series"]}]}]}))
    .unwrap();
    assert!(posting.posts());
    assert_eq!(posting.posted_read_lines(), ["POST /rpc {\"a\":1}"]);
    assert!(posting.paths().contains(&"POST /rpc {\"a\":1}".to_string()));
}

#[test]
fn review_limits_hold() {
    // Encoded dots, reserved headers, header values without the key.
    assert!(!path_ok("/%2e%2e/radarr/api"));
    assert!(sonarr_with(|v| v["reads"][0]["path"] = "/a%2Fb".into()).is_err());
    for name in [
        "Host",
        "Transfer-Encoding",
        "X-Forwarded-For",
        "X-Bottleship-User",
        "Cookie",
    ] {
        assert!(
            sonarr_with(|v| v["sign_in"]["name"] = name.into()).is_err(),
            "{name}"
        );
    }
    assert!(sonarr_with(|v| v["sign_in"]["value"] = "fixed".into()).is_err());
    // Long lists and many placeholders.
    assert!(
        sonarr_with(
            |v| v["reads"][0]["lines"][0]["detail"] = serde_json::json!(vec!["episode_code"; 9])
        )
        .is_err()
    );
    assert!(sonarr_with(|v| v["words"]["series"] = "{a}".repeat(17).into()).is_err());
    assert!(sonarr_with(|v| v["version"] = "1".repeat(40).into()).is_err());
    // A login body that isn't JSON, or has no key.
    let login = |body: &str| {
        sonarr_with(|v| {
            v["sign_in"] = serde_json::json!({"style": "login", "path": "/api/auth",
                "body": body, "token": "session.sid", "header": "X-Sid"});
        })
    };
    assert!(login("{\"password\":\"{key}\"}").is_ok());
    // Sign-out only to the sign-in path (step 31 review).
    let signing_out = |out: &str| {
        sonarr_with(|v| {
            v["sign_in"] = serde_json::json!({"style": "login", "path": "/api/auth",
                "body": "{\"password\":\"{key}\"}", "token": "session.sid",
                "header": "X-Sid", "sign_out": out});
        })
    };
    assert!(signing_out("/api/auth").is_ok());
    assert!(signing_out("/api/domains/deny/exact/x").is_err());
    // An accounts section: only the shapes that are safe.
    let accounts = |create: serde_json::Value, remove: serde_json::Value| {
        sonarr_with(|v| v["accounts"] = serde_json::json!({"create": create, "remove": remove}))
    };
    let good_create = serde_json::json!({"method": "POST", "path": "/Users/New",
        "body": "{\"Name\":\"{username}\",\"Password\":\"{password}\"}", "id": "Id"});
    let good_remove = serde_json::json!({"method": "DELETE", "path": "/Users/{id}"});
    assert!(accounts(good_create.clone(), good_remove.clone()).is_ok());
    for bad in [
        serde_json::json!({"method": "GET", "path": "/Users/New", "body": "{}", "id": "Id"}),
        serde_json::json!({"method": "PUT", "path": "/Users/New", "body": "{}", "id": "Id"}),
        serde_json::json!({"method": "POST", "path": "/Users/New?x={key}", "body": "{}", "id": "Id"}),
        serde_json::json!({"method": "POST", "path": "/Users/New", "body": "{\"k\":\"{key}\"}", "id": "Id"}),
        serde_json::json!({"method": "POST", "path": "/Users/New", "body": "not json", "id": "Id"}),
        serde_json::json!({"method": "POST", "path": "/Users/New", "body": "{}"}),
    ] {
        assert!(accounts(bad.clone(), good_remove.clone()).is_err(), "{bad}");
    }
    for bad in [
        serde_json::json!({"method": "DELETE", "path": "/Users/x"}),
        serde_json::json!({"method": "DELETE", "path": "/Users/{id}/{id}"}),
        serde_json::json!({"method": "GET", "path": "/Users/{id}"}),
    ] {
        assert!(accounts(good_create.clone(), bad.clone()).is_err(), "{bad}");
    }
    let values = |username, password, email, domain| AccountValues {
        username,
        password,
        email,
        domain,
    };
    assert_eq!(
        account_body("{\"Name\":\"{username}\"}", &values("a\"b", "p", "", "")).unwrap(),
        "{\"Name\":\"a\\\"b\"}"
    );
    // One pass: typed text is never filled in again.
    assert_eq!(
        account_body(
            "{\"N\":\"{username}\",\"P\":\"{password}\",\"D\":\"{domain}\"}",
            &values("{password}", "ab{email}cd", "x", "{username}")
        )
        .unwrap(),
        "{\"N\":\"{password}\",\"P\":\"ab{email}cd\",\"D\":\"{username}\"}"
    );
    assert!(account_id_ok("d8e68093023847ccbe83c0aea9fd4312"));
    assert!(account_id_ok("@robin:example.com") && account_id_ok("robin.smith"));
    for bad in ["../System", "a/b", "a?b", "..", ".", "a..b", "a b", "a%2Fb"] {
        assert!(!account_id_ok(bad), "{bad}");
    }
    // "other" is reserved.
    assert!(sonarr_with(|v| v["key"] = "other".into()).is_err());
    assert!(login("{\"password\":\"fixed\"}").is_err());
    assert!(login("not json {key}").is_err());
}

#[test]
fn a_line_showing_the_key_is_dropped() {
    let mut lines = vec![
        Line::new("fine", "", None),
        Line::new("key is d722ed44963a4b48", "", None),
        Line::new("x", "token abcdefgh12345678", None),
    ];
    keep_secrets_off(&mut lines, &["d722ed44963a4b48", "abcdefgh12345678"]);
    assert_eq!(lines.len(), 1);
    // In a cell (the table face) or a picture's path, plain or encoded, too.
    let cell = |text: &str| crate::widgets::Cell {
        label: "User".into(),
        text: text.into(),
    };
    let mut lines = vec![
        Line::new("fine", "", None).with_cells(vec![cell("robin")]),
        Line::new("a", "", None).with_cells(vec![cell("d722ed44963a4b48")]),
        Line::new("b", "", None).with_picture(Some("/i?x=d722ed44963a4b48".into())),
        Line::new("c", "", None).with_picture(Some("/i?x=ab%63defgh12345678".into())),
    ];
    keep_secrets_off(&mut lines, &["d722ed44963a4b48", "abcdefgh12345678"]);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].main, "fine");
}

#[test]
fn unknown_fields_and_bad_parts_are_refused() {
    let mut plain: Value =
        serde_json::from_str(include_str!("../../integrations/sonarr.json")).unwrap();
    // Without its privacy sheet (built-in files only), so it reads well.
    plain.as_object_mut().unwrap().remove("privacy");
    let good = &plain.to_string();
    assert!(read(good.as_bytes()).is_ok());
    let mut value: Value = serde_json::from_str(good).unwrap();
    value["run"] = Value::String("rm -rf /".into());
    assert!(read(value.to_string().as_bytes()).is_err());
    let mut value: Value = serde_json::from_str(good).unwrap();
    value["reads"][0]["path"] = Value::String("https://elsewhere/api".into());
    assert!(read(value.to_string().as_bytes()).is_err());
    let mut value: Value = serde_json::from_str(good).unwrap();
    value["words"]["series"] = Value::String("{series.title|exec}".into());
    assert!(read(value.to_string().as_bytes()).is_err());
}

// ----- Stalwart over JMAP (step 45, f132) --------------------------------

fn stalwart_file(lock: bool) -> Value {
    let text = if lock {
        include_str!("../../integrations/stalwart-lock.json")
    } else {
        include_str!("../../integrations/stalwart.json")
    };
    serde_json::from_str(text).unwrap()
}

fn stalwart_with(lock: bool, change: impl FnOnce(&mut Value)) -> Result<Integration, Refused> {
    let mut file = stalwart_file(lock);
    change(&mut file);
    read_any(file.to_string().as_bytes())
}

#[test]
fn both_stalwart_files_load_and_only_built_in_files_may_use_them() {
    for (lock, key) in [(false, "stalwart"), (true, "stalwart-lock")] {
        let integration = stalwart_with(lock, |_| {}).unwrap();
        assert_eq!(integration.key, key);
        assert_eq!(built_in(key).unwrap().key, key);
        // An uploaded copy is refused (the read that posts, and more).
        assert!(read(stalwart_file(lock).to_string().as_bytes()).is_err());
    }
    // The default file can't lock or delete: nothing is sent on removal.
    let integration = built_in("stalwart").unwrap();
    let accounts = integration.accounts.unwrap();
    assert_eq!(accounts.remove.style, RemoveStyle::ByHand);
    assert!(accounts.remove.path.is_empty() && accounts.remove.body.is_none());
    let locking = built_in("stalwart-lock").unwrap().accounts.unwrap();
    assert!(locking.remove.jmap && locking.remove.style == RemoveStyle::Lock);
}

fn set_at(file: &mut Value, at: &str, value: Value) {
    *file.pointer_mut(at).unwrap() = value;
}

fn swap_in(file: &mut Value, at: &str, from: &str, to: &str) {
    let text = file
        .pointer(at)
        .unwrap()
        .as_str()
        .unwrap()
        .replace(from, to);
    *file.pointer_mut(at).unwrap() = Value::String(text);
}

type Change = fn(&mut Value);

#[test]
fn a_jmap_section_that_breaks_the_rules_is_refused() {
    let cases: [(&str, Change); 20] = [
        ("GET", |f| {
            set_at(f, "/accounts/create/method", "GET".into())
        }),
        ("PUT", |f| {
            set_at(f, "/accounts/create/method", "PUT".into())
        }),
        ("a placeholder in the path", |f| {
            set_at(f, "/accounts/create/path", "/jmap/{username}".into())
        }),
        ("body_form", |f| {
            f["accounts"]["create"]["body_form"] = serde_json::json!({"a": "b"})
        }),
        ("create.id", |f| f["accounts"]["create"]["id"] = "id".into()),
        ("no create/new", |f| {
            swap_in(f, "/accounts/create/body", "\"create\"", "\"make\"")
        }),
        ("no c1", |f| {
            swap_in(f, "/accounts/create/body", "\"c1\"", "\"c2\"")
        }),
        ("{domain_id} twice", |f| {
            swap_in(
                f,
                "/accounts/create/body",
                "Made by Bottleship",
                "{domain_id}",
            )
        }),
        ("{id} in a create body", |f| {
            swap_in(f, "/accounts/create/body", "Made by Bottleship", "{id}")
        }),
        ("no domain_id with {domain_id}", |f| {
            f["accounts"]["create"]
                .as_object_mut()
                .unwrap()
                .remove("domain_id");
        }),
        ("domain_id without jmap", |f| {
            f["accounts"]["create"]["jmap"] = false.into()
        }),
        ("domain_id body with {password}", |f| {
            swap_in(
                f,
                "/accounts/create/domain_id/body",
                "{domain}",
                "{password}",
            )
        }),
        ("domain_id with no at", |f| {
            set_at(f, "/accounts/create/domain_id/at", "".into())
        }),
        ("login with {email}", |f| {
            set_at(f, "/accounts/login", "{email}".into())
        }),
        ("login too long", |f| {
            set_at(f, "/accounts/login", "x".repeat(101).into())
        }),
        ("by_hand with a path", |f| {
            f["accounts"]["remove"]["path"] = "/x".into()
        }),
        ("by_hand with a method", |f| {
            f["accounts"]["remove"]["method"] = "POST".into()
        }),
        ("by_hand with a body", |f| {
            f["accounts"]["remove"]["body"] = "{}".into()
        }),
        ("by_hand with jmap", |f| {
            f["accounts"]["remove"]["jmap"] = true.into()
        }),
        ("by_hand as the create style", |f| {
            f["accounts"]["create"]["style"] = "by_hand".into()
        }),
    ];
    for (name, change) in cases {
        assert!(stalwart_with(false, change).is_err(), "default: {name}");
    }
    let lock_cases: [(&str, Change); 9] = [
        ("{id} twice", |f| {
            swap_in(f, "/accounts/remove/body", "authenticate", "{id}")
        }),
        ("no {id}", |f| {
            swap_in(f, "/accounts/remove/body", "{id}", "x")
        }),
        ("{password}", |f| {
            swap_in(f, "/accounts/remove/body", "authenticate", "{password}")
        }),
        ("{username}", |f| {
            swap_in(f, "/accounts/remove/body", "authenticate", "{username}")
        }),
        ("no c1", |f| {
            swap_in(f, "/accounts/remove/body", "\"c1\"", "\"c2\"")
        }),
        ("{id} in the path", |f| {
            set_at(f, "/accounts/remove/path", "/jmap/{id}".into())
        }),
        ("not a lock", |f| {
            set_at(f, "/accounts/remove/style", "delete".into())
        }),
        ("GET", |f| {
            set_at(f, "/accounts/remove/method", "GET".into())
        }),
        ("PUT", |f| {
            set_at(f, "/accounts/remove/method", "PUT".into())
        }),
    ];
    for (name, change) in lock_cases {
        assert!(stalwart_with(true, change).is_err(), "lock: {name}");
    }
    // A jmap delete (not a lock) is refused too.
    assert!(
        stalwart_with(true, |file| {
            file["accounts"]["remove"]["style"] = "delete".into();
            file["accounts"]["remove"]
                .as_object_mut()
                .unwrap()
                .remove("body");
        })
        .is_err()
    );
}

#[test]
fn every_new_stalwart_power_is_built_in_only_on_its_own_line() {
    let accounts = |create: Value, remove: Value, extra: Value| -> Accounts {
        let mut value = serde_json::json!({"create": create, "remove": remove});
        for (k, v) in extra.as_object().unwrap() {
            value[k] = v.clone();
        }
        serde_json::from_value(value).unwrap()
    };
    let plain_create =
        serde_json::json!({"method": "POST", "path": "/u", "body": "{}", "id": "id"});
    let plain_remove = serde_json::json!({"method": "DELETE", "path": "/u/{id}"});
    assert!(!accounts_built_in_only(&accounts(
        plain_create.clone(),
        plain_remove.clone(),
        serde_json::json!({})
    )));
    let mut jmap = plain_create.clone();
    jmap["jmap"] = true.into();
    let mut with_domain = plain_create.clone();
    with_domain["domain_id"] = serde_json::json!({"body": "{}", "at": "x"});
    let mut in_body = plain_create.clone();
    in_body["body"] = "{\"d\":\"{domain_id}\"}".into();
    let mut domain_in_domain_body = plain_create.clone();
    domain_in_domain_body["domain_id"] =
        serde_json::json!({"body": "{\"d\":\"{domain}\"}", "at": "x"});
    for (create, remove, extra, what) in [
        (
            jmap,
            plain_remove.clone(),
            serde_json::json!({}),
            "jmap create",
        ),
        (
            with_domain,
            plain_remove.clone(),
            serde_json::json!({}),
            "domain_id",
        ),
        (
            in_body,
            plain_remove.clone(),
            serde_json::json!({}),
            "{domain_id}",
        ),
        (
            domain_in_domain_body,
            plain_remove.clone(),
            serde_json::json!({}),
            "{domain} in domain_id.body",
        ),
        (
            plain_create.clone(),
            serde_json::json!({"style": "by_hand"}),
            serde_json::json!({}),
            "by_hand",
        ),
        (
            plain_create.clone(),
            serde_json::json!({"method": "POST", "path": "/j", "jmap": true, "style": "lock", "body": "{}"}),
            serde_json::json!({}),
            "jmap lock",
        ),
        (
            plain_create.clone(),
            serde_json::json!({"method": "POST", "path": "/j", "body": "{\"i\":\"{id}\"}"}),
            serde_json::json!({}),
            "{id} in a body",
        ),
        (
            plain_create.clone(),
            plain_remove.clone(),
            serde_json::json!({"login": "{username}"}),
            "login",
        ),
    ] {
        assert!(
            accounts_built_in_only(&accounts(create, remove, extra)),
            "{what}"
        );
    }
}

/// The answers as the real Stalwart 1.1.1 gives them
/// (~/caddy-test/stalwart/answers, shortened).
fn domain_answer(ids: &str) -> String {
    format!(
        r#"{{"methodResponses":[["x:Domain/query",{{"accountId":"j","queryState":"n","canCalculateChanges":true,"position":0,"ids":{ids}}},"c1"]],"sessionState":"s"}}"#
    )
}

fn set_answer(inside: &str) -> String {
    format!(
        r#"{{"methodResponses":[["x:Account/set",{{"accountId":"j",{inside}}},"c1"]],"sessionState":"s"}}"#
    )
}

const ROBIN_MAIL: AccountValues<'static> = AccountValues {
    username: "robin",
    password: "pw-123",
    email: "robin@members.invalid",
    domain: "example.org",
};

type Seen = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

async fn make_with(script: Script) -> (Result<String, Problem>, Seen) {
    let integration = built_in("stalwart").unwrap();
    let (target, seen) = scripted_app(script).await;
    (
        make_account(&integration, &target, "the-key", &ROBIN_MAIL).await,
        seen,
    )
}

fn is_domain_request(request: &str) -> bool {
    request.contains("x:Domain/query")
}

fn created_k(request: &str) -> (&'static str, String) {
    if is_domain_request(request) {
        ("200 OK", domain_answer(r#"["b"]"#))
    } else {
        ("200 OK", set_answer(r#""created":{"new":{"id":"k"}}"#))
    }
}

#[tokio::test]
async fn a_mailbox_is_made_with_the_id_stalwart_gives() {
    let (made, seen) = make_with(created_k).await;
    assert_eq!(made.unwrap(), "k");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert!(seen[0].starts_with("POST /jmap/ "));
    assert!(seen[0].contains("\"name\": \"example.org\""));
    let sent: Value = serde_json::from_str(seen[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let new = &sent["methodCalls"][0][1]["create"]["new"];
    assert_eq!(new["name"], "robin");
    assert_eq!(new["domainId"], "b");
    assert_eq!(new["credentials"]["0"]["secret"], "pw-123");
    assert_eq!(new["quotas"]["maxDiskQuota"], 5_368_709_120_u64);
    // Ordinary user only: no roles or permissions are sent.
    assert!(new.get("roles").is_none() && new.get("permissions").is_none());
    assert!(
        seen[1]
            .to_ascii_lowercase()
            .contains("authorization: bearer the-key")
    );
}

fn not_created(request: &str, why: &'static str) -> (&'static str, String) {
    if is_domain_request(request) {
        ("200 OK", domain_answer(r#"["b"]"#))
    } else {
        (
            "200 OK",
            set_answer(&format!(r#""notCreated":{{"new":{why}}}"#)),
        )
    }
}

#[tokio::test]
async fn a_taken_mailbox_is_taken_and_the_existing_id_is_never_used() {
    // primaryKeyViolation on the email: taken; the objectId's id isn't read.
    let (made, _) = make_with(|r| {
        not_created(r, r#"{"type":"primaryKeyViolation","properties":["email"],"objectId":{"object":"Account","id":"zz"}}"#)
    })
    .await;
    assert_eq!(made, Err(Problem::Taken));
    // The same type on another property, or none, isn't "taken".
    let (made, _) = make_with(|r| {
        not_created(r, r#"{"type":"primaryKeyViolation","properties":["name"],"objectId":{"object":"Account","id":"zz"}}"#)
    })
    .await;
    assert_eq!(made, Err(Problem::Unreadable));
    let (made, _) = make_with(|r| {
        not_created(
            r,
            r#"{"type":"primaryKeyViolation","objectId":{"object":"Account","id":"zz"}}"#,
        )
    })
    .await;
    assert_eq!(made, Err(Problem::Unreadable));
}

#[tokio::test]
async fn stalwarts_refusals_inside_a_200_are_read() {
    let (made, _) = make_with(|r| {
        not_created(
            r,
            r#"{"type":"forbidden","description":"You are not authorized to grant permissions"}"#,
        )
    })
    .await;
    assert_eq!(made, Err(Problem::Refused));
    let (made, _) = make_with(|_| ("200 OK", r#"{"methodResponses":[["error",{"type":"forbidden","description":"x"},"c1"]],"sessionState":"s"}"#.into())).await;
    assert_eq!(made, Err(Problem::Refused));
    // Another error type: unreadable.
    let (made, _) = make_with(|_| {
        (
            "200 OK",
            r#"{"methodResponses":[["error",{"type":"serverFail"},"c1"]]}"#.into(),
        )
    })
    .await;
    assert_eq!(made, Err(Problem::Unreadable));
    // The domain isn't there; or two of it; or a wrong shape.
    let (made, seen) = make_with(|_| ("200 OK", domain_answer("[]"))).await;
    assert_eq!(made, Err(Problem::DomainUnknown));
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "no create after an unknown domain"
    );
    let (made, _) = make_with(|_| ("200 OK", domain_answer(r#"["b","c"]"#))).await;
    assert_eq!(made, Err(Problem::Unreadable));
    let (made, _) = make_with(|_| ("200 OK", domain_answer(r#"[7]"#))).await;
    assert_eq!(made, Err(Problem::Unreadable));
    let (made, _) = make_with(|_| ("200 OK", domain_answer(r#"["a b"]"#))).await;
    assert_eq!(made, Err(Problem::Unreadable));
}

fn made_answer(request: &str, answer: &'static str) -> (&'static str, String) {
    if is_domain_request(request) {
        ("200 OK", domain_answer(r#"["b"]"#))
    } else {
        ("200 OK", answer.to_string())
    }
}

#[tokio::test]
async fn a_jmap_answer_that_isnt_exactly_the_one_asked_for_is_unreadable() {
    let wrong: [Script; 8] = [
        // Two responses.
        |r| {
            made_answer(
                r,
                r#"{"methodResponses":[["x:Account/set",{"created":{"new":{"id":"k"}}},"c1"],["x:Account/set",{"created":{"new":{"id":"m"}}},"c1"]]}"#,
            )
        },
        // A wrong method name; a wrong call id.
        |r| {
            made_answer(
                r,
                r#"{"methodResponses":[["x:Domain/set",{"created":{"new":{"id":"k"}}},"c1"]]}"#,
            )
        },
        |r| {
            made_answer(
                r,
                r#"{"methodResponses":[["x:Account/set",{"created":{"new":{"id":"k"}}},"c2"]]}"#,
            )
        },
        // created with another key, or two keys.
        |r| {
            made_answer(
                r,
                r#"{"methodResponses":[["x:Account/set",{"created":{"other":{"id":"k"}}},"c1"]]}"#,
            )
        },
        |r| {
            made_answer(
                r,
                r#"{"methodResponses":[["x:Account/set",{"created":{"new":{"id":"k"},"x":{"id":"m"}}},"c1"]]}"#,
            )
        },
        // A 200 with no methodResponses; an id that isn't plain.
        |r| made_answer(r, r#"{"id":"k"}"#),
        |r| {
            made_answer(
                r,
                r#"{"methodResponses":[["x:Account/set",{"created":{"new":{"id":"../x"}}},"c1"]]}"#,
            )
        },
        // Created and refused together.
        |r| {
            made_answer(
                r,
                r#"{"methodResponses":[["x:Account/set",{"created":{"new":{"id":"k"}},"notCreated":{"x":{"type":"forbidden"}}},"c1"]]}"#,
            )
        },
    ];
    for (index, script) in wrong.into_iter().enumerate() {
        let (made, _) = make_with(script).await;
        assert_eq!(made, Err(Problem::Unreadable), "case {index}");
    }
    // Not JSON at all.
    let (made, _) = make_with(|_| ("200 OK", "<html>hi</html>".into())).await;
    assert_eq!(made, Err(Problem::Unreadable));
}

#[tokio::test]
async fn a_refused_key_is_never_asked_again() {
    let scripts: [Script; 2] = [
        |_| ("401 Unauthorized", String::new()),
        |_| ("403 Forbidden", String::new()),
    ];
    for script in scripts {
        let integration = built_in("stalwart").unwrap();
        let (target, seen) = scripted_app(script).await;
        let made = make_account(&integration, &target, "the-key", &ROBIN_MAIL).await;
        assert_eq!(made, Err(Problem::Refused));
        assert_eq!(seen.lock().unwrap().len(), 1, "asked once");
        // The tile's read, too.
        let (target, seen) = scripted_app(script).await;
        assert_eq!(
            run(&integration, &target, Some("the-key"), 0)
                .await
                .unwrap_err(),
            Problem::Refused
        );
        assert_eq!(seen.lock().unwrap().len(), 1, "read asked once");
        // And a lock.
        let locking = built_in("stalwart-lock").unwrap();
        let (target, seen) = scripted_app(script).await;
        assert_eq!(
            remove_account(&locking, &target, "the-key", "k", "robin").await,
            Err(Problem::Refused)
        );
        assert_eq!(seen.lock().unwrap().len(), 1, "lock asked once");
    }
}

fn name_is_robin(request: &str) -> Option<(&'static str, String)> {
    request.contains("x:Account/get").then(|| {
        (
            "200 OK",
            r#"{"methodResponses":[["x:Account/get",{"accountId":"j","list":[{"id":"d","name":"robin"}],"notFound":[]},"c1"]]}"#.to_string(),
        )
    })
}

fn name_is_nora(request: &str) -> Option<(&'static str, String)> {
    request.contains("x:Account/get").then(|| {
        (
            "200 OK",
            r#"{"methodResponses":[["x:Account/get",{"accountId":"j","list":[{"id":"d","name":"nora"}],"notFound":[]},"c1"]]}"#.to_string(),
        )
    })
}

fn nobody(request: &str) -> Option<(&'static str, String)> {
    request.contains("x:Account/get").then(|| {
        (
            "200 OK",
            r#"{"methodResponses":[["x:Account/get",{"accountId":"j","list":[],"notFound":["d"]},"c1"]]}"#.to_string(),
        )
    })
}

async fn lock_with_name(script: Script) -> (Result<(), Problem>, Seen) {
    let integration = built_in("stalwart-lock").unwrap();
    let (target, seen) = scripted_app_with(name_is_nora, script).await;
    (
        remove_account(&integration, &target, "the-key", "d", "robin").await,
        seen,
    )
}

async fn lock_with_none(script: Script) -> (Result<(), Problem>, Seen) {
    let integration = built_in("stalwart-lock").unwrap();
    let (target, seen) = scripted_app_with(nobody, script).await;
    (
        remove_account(&integration, &target, "the-key", "d", "robin").await,
        seen,
    )
}

async fn lock_with(script: Script) -> (Result<(), Problem>, Seen) {
    let integration = built_in("stalwart-lock").unwrap();
    let (target, seen) = scripted_app_with(name_is_robin, script).await;
    (
        remove_account(&integration, &target, "the-key", "d", "robin").await,
        seen,
    )
}

#[tokio::test]
async fn a_lock_counts_only_when_stalwart_names_that_account() {
    let (done, seen) = lock_with(|_| ("200 OK", set_answer(r#""updated":{"d":null}"#))).await;
    assert_eq!(done, Ok(()));
    let seen = seen.lock().unwrap().clone();
    assert!(seen[0].contains("x:Account/get") && seen[0].contains("\"properties\""));
    let sent: Value = serde_json::from_str(seen[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let update = &sent["methodCalls"][0][1]["update"]["d"]["permissions"];
    assert_eq!(update["@type"], "Merge");
    assert_eq!(update["disabledPermissions"]["authenticate"], true);
    // A different id, an extra id, or none: never done.
    let wrong: [Script; 5] = [
        |_| ("200 OK", set_answer(r#""updated":{"x":null}"#)),
        |_| ("200 OK", set_answer(r#""updated":{"d":null,"x":null}"#)),
        |_| ("200 OK", set_answer(r#""updated":{}"#)),
        |_| ("200 OK", set_answer(r#""updated":null"#)),
        |_| {
            (
                "200 OK",
                set_answer(r#""updated":{"d":null},"notUpdated":{"x":{"type":"forbidden"}}"#),
            )
        },
    ];
    for (index, script) in wrong.into_iter().enumerate() {
        let (done, _) = lock_with(script).await;
        assert_eq!(done, Err(Problem::Unreadable), "case {index}");
    }
    // notUpdated: notFound is a problem (never "removed"), forbidden is refused.
    let (done, _) = lock_with(|_| {
        (
            "200 OK",
            set_answer(r#""notUpdated":{"d":{"type":"notFound"}}"#),
        )
    })
    .await;
    assert_eq!(done, Err(Problem::Status(404)));
    let (done, _) = lock_with(|_| {
        (
            "200 OK",
            set_answer(r#""notUpdated":{"d":{"type":"forbidden"}}"#),
        )
    })
    .await;
    assert_eq!(done, Err(Problem::Refused));
    let (done, _) = lock_with(|_| {
        (
            "200 OK",
            set_answer(r#""notUpdated":{"d":{"type":"invalidProperties"}}"#),
        )
    })
    .await;
    assert_eq!(done, Err(Problem::Unreadable));
    // A bare 404, even with a JSON body, is never "removed" for a lock.
    let (done, _) = lock_with(|_| ("404 Not Found", r#"{"x":1}"#.into())).await;
    assert_eq!(done, Err(Problem::Status(404)));
    // The id can't be anything but plain.
    let integration = built_in("stalwart-lock").unwrap();
    let (target, seen) = scripted_app(|_| ("200 OK", "{}".into())).await;
    assert!(
        remove_account(&integration, &target, "k", "d\"}]", "robin")
            .await
            .is_err()
    );
    assert!(seen.lock().unwrap().is_empty());
    // Stalwart hands ids out again: an id that is now someone else's
    // mailbox is never locked, and nothing but the name is asked.
    let (done, seen) = lock_with_name(|_| ("200 OK", set_answer(r#""updated":{"d":null}"#))).await;
    assert_eq!(done, Err(Problem::NotTheSame));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|r| !r.contains("x:Account/set"))
    );
    // An id with no account: a problem, and no lock is sent.
    let (done, seen) = lock_with_none(|_| ("200 OK", set_answer(r#""updated":{"d":null}"#))).await;
    assert_eq!(done, Err(Problem::Status(404)));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|r| !r.contains("x:Account/set"))
    );
}

#[tokio::test]
async fn the_stalwart_tile_counts_mail_domains_and_a_key_never_shows() {
    let integration = built_in("stalwart").unwrap();
    let (target, seen) = scripted_app(|_| {
        (
            "200 OK",
            r#"{"methodResponses":[["x:Domain/query",{"accountId":"j","queryState":"n","canCalculateChanges":true,"position":0,"ids":["b"],"total":1},"c1"]],"sessionState":"s"}"#.into(),
        )
    })
    .await;
    let lines = run(&integration, &target, Some("the-key"), 0)
        .await
        .unwrap();
    assert_eq!(lines[0].main, "1");
    assert!(lines[0].sub.contains("Mail domains"));
    let seen = seen.lock().unwrap().clone();
    assert!(seen[0].starts_with("POST /jmap/ "));
    assert!(seen[0].contains("calculateTotal"));
    // No key: nothing is sent.
    assert_eq!(
        run(&integration, &target, None, 0).await.unwrap_err(),
        Problem::NoKey
    );
}

#[tokio::test]
async fn the_key_is_in_no_stored_problem() {
    // Whatever Stalwart says, a stored problem holds only a code.
    let scripts: [Script; 3] = [
        |_| {
            ("200 OK", r#"{"methodResponses":[["error",{"type":"forbidden","description":"bad the-key"},"c1"]]}"#.into())
        },
        |_| ("500 Oops", "the-key".into()),
        |_| ("200 OK", "the-key".into()),
    ];
    for script in scripts {
        let (made, _) = make_with(script).await;
        let stored = made.unwrap_err().to_stored();
        assert!(!stored.contains("the-key"), "{stored}");
    }
}

#[test]
fn a_total_the_app_left_out_is_missing_and_not_0() {
    let numbers = |key: &str, view: &str, answer: Value| {
        let integration = built_in(key).unwrap();
        let read = match view {
            "" => &integration.reads[0],
            view => &integration.views[view][0],
        };
        lines_and_numbers(&integration, read, &answer, 0).map(|(lines, numbers)| {
            let main = lines.first().map(|line| line.main.clone());
            (main, numbers)
        })
    };
    let named = |name: &str, value: f64| (name.to_string(), value);
    let speeds = |answer| numbers("qbittorrent", "graph", answer).unwrap().1;
    // A real 0 is kept.
    assert_eq!(
        speeds(serde_json::json!({"dl_info_speed": 0, "up_info_speed": 7})),
        [
            named("count", 1.0),
            named("download", 0.0),
            named("upload", 7.0)
        ]
    );
    // Left out, null or not a number: missing, and the other one stays.
    for answer in [
        serde_json::json!({"up_info_speed": 7}),
        serde_json::json!({"dl_info_speed": null, "up_info_speed": 7}),
        serde_json::json!({"dl_info_speed": "?", "up_info_speed": 7}),
    ] {
        assert_eq!(speeds(answer), [named("count", 1.0), named("upload", 7.0)]);
    }
    let sizes = |answer| numbers("ollama", "", answer).unwrap();
    // Rows without it don't hide the ones that have it.
    let some = sizes(serde_json::json!({"models": [{"size": 5}, {"name": "a"}]}));
    assert_eq!(some.1, [named("count", 2.0), named("disk", 5.0)]);
    // In none of them: the tile still says how many there are.
    let none = sizes(serde_json::json!({"models": [{"name": "a"}, {"name": "b"}]}));
    assert_eq!(none, (Some("2".to_string()), vec![named("count", 2.0)]));
    // Nothing to add up is still 0.
    let empty = sizes(serde_json::json!({"models": []}));
    assert_eq!(empty.1, [named("count", 0.0), named("disk", 0.0)]);
    // A tile whose main number is missing says so rather than showing 0.
    assert_eq!(
        numbers("matomo", "", serde_json::json!([{"idsite": 1}])).unwrap_err(),
        Problem::Unreadable
    );
}

/// Widget faces, part 4: a picture's template, and what a value may add.
#[test]
fn a_pictures_path_is_only_ever_a_plain_path_on_the_app() {
    use check::picture_template_ok;
    for good in [
        "/Items/{Id|encode}/Images/Primary?fillHeight=144",
        "/photo/:/transcode?width=96&url={thumb|artwork|encode}",
    ] {
        assert!(picture_template_ok(good), "{good}");
    }
    for bad in [
        "/Items/{Id}/Images/Primary",
        "/Items/{Id|encode|count}/x",
        "{Id|encode}",
        "//{host|encode}/x",
        "/a/../{Id|encode}",
        "/a/{Id|encode",
        "/a/}{Id|encode}",
        "https://elsewhere/{Id|encode}",
    ] {
        assert!(!picture_template_ok(bad), "{bad}");
    }
    let fill = |template: &str, row: Value| {
        template::fill(
            template,
            &Context {
                row: &row,
                soonest: None,
                words: None,
            },
        )
    };
    // A value can never be `.` or `..`, or add a `/`, `?` or `#`.
    assert_eq!(
        fill("/Items/{Id|encode}/x", serde_json::json!({"Id": ".."})).as_deref(),
        Some("/Items/%2E%2E/x")
    );
    assert_eq!(
        fill("/e/{Id|encode}/x", serde_json::json!({"Id": "17.5-ab"})).as_deref(),
        Some("/e/17.5-ab/x")
    );
    assert_eq!(
        fill("/i?u={Id|encode}", serde_json::json!({"Id": "a/b?c#d"})).as_deref(),
        Some("/i?u=a%2Fb%3Fc%23d")
    );
    // Plex: only its own artwork paths, never an address its resizer would
    // fetch for us.
    let art = "/t?url={thumb|artwork|encode}";
    assert_eq!(
        fill(
            art,
            serde_json::json!({"thumb": "/library/metadata/5/thumb/17"})
        )
        .as_deref(),
        Some("/t?url=%2Flibrary%2Fmetadata%2F5%2Fthumb%2F17")
    );
    for bad in [
        "http://169.254.169.254/latest",
        "//evil.example/x",
        "/library/../x",
        "/library/metadata/5/thumb/17?x=1",
        "/a//b",
    ] {
        assert_eq!(
            fill(art, serde_json::json!({ "thumb": bad })),
            None,
            "{bad}"
        );
    }
    // Only Bottleship's own files may ask for pictures.
    assert!(
        sonarr_with(|v| v["reads"][0]["lines"][0]["picture"] = "/x/{id|encode}".into()).is_err()
    );
    // And their own files only with a sign-in that sends the key once.
    for file in [
        include_str!("../../integrations/jellyfin.json"),
        include_str!("../../integrations/plex.json"),
    ] {
        let found = read_any(file.as_bytes()).unwrap();
        assert!(
            found
                .all_reads()
                .any(|read| read.lines.iter().any(|line| line.picture.is_some()))
        );
    }
}

#[test]
fn an_image_is_one_name_whatever_its_tag_digest_or_start() {
    for image in [
        "docker.io/linuxserver/sonarr:latest",
        "linuxserver/sonarr@sha256:abc123",
        "LinuxServer/Sonarr",
        "docker.io/linuxserver/sonarr:4.0@sha256:abc",
    ] {
        assert_eq!(image_name(image), "linuxserver/sonarr", "{image}");
    }
    assert_eq!(image_name("reg:5000/a/b:1"), "reg:5000/a/b");
    assert_eq!(image_name("docker.io/library/nginx"), "nginx");
    assert_eq!(image_name("nginx:1.27"), "nginx");
}

/// Jellyfin counts every match unless told not to, which on a big library is most of half the
/// time this read takes; the count is never shown.
#[test]
fn jellyfins_newest_items_are_asked_for_without_a_total() {
    let file: serde_json::Value =
        serde_json::from_str(include_str!("../../integrations/jellyfin.json")).unwrap();
    let path = file["views"]["latest"][0]["path"].as_str().unwrap();
    assert!(path.contains("&EnableTotalRecordCount=false"), "{path}");
}

#[test]
fn built_in_files_list_their_images_once_and_exactly() {
    let mut seen: Vec<String> = Vec::new();
    for (key, _) in BUILT_IN {
        let Some(find) = built_in(key).and_then(|integration| integration.find) else {
            continue;
        };
        assert!(find.images.len() <= MAX_FIND_IMAGES, "{key}");
        for image in find.images {
            assert_eq!(
                image_name(&image),
                image,
                "{key}: {image} isn't written as a name"
            );
            assert!(!seen.contains(&image), "{image} is listed twice");
            seen.push(image);
        }
    }
    assert!(seen.len() > 10);
}

#[test]
fn the_ports_the_network_page_knows_agree_with_the_files() {
    for (port, kind) in [
        (8096, "jellyfin"),
        (8989, "sonarr"),
        (7878, "radarr"),
        (9696, "prowlarr"),
        (32400, "plex"),
        (2283, "immich"),
        (8686, "lidarr"),
        (5055, "seerr"),
    ] {
        assert_eq!(crate::network::ports::app_kind(port), Some(kind));
        let find = built_in(kind).and_then(|integration| integration.find);
        assert_eq!(find.and_then(|find| find.port), Some(port), "{kind}");
    }
}

#[test]
fn a_plugin_may_say_how_to_find_its_app_but_not_with_a_sloppy_name() {
    let base = |find: &str| -> Vec<u8> {
        let mut text = std::fs::read_to_string("integrations/sonarr.json").unwrap();
        let start = text.find("  \"find\"").unwrap();
        let end = text[start..].find("},\n").unwrap() + start + 3;
        text.replace_range(start..end, find);
        // A plugin carries no privacy sheet.
        let mut value: Value = serde_json::from_str(&text).unwrap();
        value.as_object_mut().unwrap().remove("privacy");
        value.to_string().into_bytes()
    };
    let good = base("  \"find\": {\"images\": [\"me/app\"], \"port\": 80},\n");
    assert!(read(&good).is_ok());
    let sloppy = base("  \"find\": {\"images\": [\"Me/App:latest\"]},\n");
    assert!(read(&sloppy).is_err());
    let none = base("");
    assert!(read(&none).unwrap().find.is_none());
}

fn custom_target(address: &str) -> Target {
    Target {
        address: crate::fetch::AppAddress::parse_connection(address).unwrap(),
        trusted: None,
    }
}

#[tokio::test]
async fn a_custom_api_shows_its_values_and_sends_the_key_as_asked() {
    use crate::integrations::custom::{How, SignIn, Spec, Value1, build};
    let (address, seen) = recording_app(
        r#"{"data": {"users": 12345, "disk": {"used": 5368709120}, "name": "Home"}}"#,
    )
    .await;
    let spec = Spec {
        name: "My Stats".into(),
        sign_in: SignIn::Bearer,
        sign_in_name: String::new(),
        path: "/api/stats".into(),
        rows: String::new(),
        values: vec![
            Value1 {
                label: "Users".into(),
                path: "data.users".into(),
                how: How::Thousands,
            },
            Value1 {
                label: "Disk".into(),
                path: "data.disk.used".into(),
                how: How::Size,
            },
            Value1 {
                label: "Name".into(),
                path: "data.name".into(),
                how: How::Text,
            },
            // Not in the answer: left out, the rest still show.
            Value1 {
                label: "Gone".into(),
                path: "data.nothing".into(),
                how: How::Text,
            },
        ],
        every: None,
    };
    let integration = read(&build(&spec, "custom-my-stats").unwrap()).unwrap();
    let lines = run(
        &integration,
        &custom_target(&address),
        Some("secret-token-1"),
        0,
    )
    .await
    .unwrap();
    let main: Vec<&str> = lines.iter().map(|line| line.main.as_str()).collect();
    assert_eq!(main, ["Users: 12,345", "Disk: 5.0 GB", "Name: Home"]);
    let asked = seen.lock().unwrap().join("\n");
    assert!(asked.starts_with("GET /api/stats HTTP/1.1"), "{asked}");
    assert!(
        asked
            .to_lowercase()
            .contains("authorization: bearer secret-token-1")
    );
}

#[tokio::test]
async fn a_custom_api_list_makes_a_line_a_row_and_only_a_few() {
    use crate::integrations::custom::{How, SignIn, Spec, Value1, build};
    let rows: Vec<String> = (1..=12)
        .map(|n| format!(r#"{{"name": "Job {n}", "state": "ok", "took": {n}}}"#))
        .collect();
    let answer: &'static str =
        Box::leak(format!(r#"{{"data": {{"items": [{}]}}}}"#, rows.join(",")).into_boxed_str());
    let (address, _seen) = recording_app(answer).await;
    let spec = Spec {
        name: "Jobs".into(),
        sign_in: SignIn::None,
        sign_in_name: String::new(),
        path: "/jobs".into(),
        rows: "data.items".into(),
        values: vec![
            Value1 {
                label: "Name".into(),
                path: "name".into(),
                how: How::Text,
            },
            Value1 {
                label: "State".into(),
                path: "state".into(),
                how: How::Text,
            },
            Value1 {
                label: "Took".into(),
                path: "took".into(),
                how: How::Whole,
            },
        ],
        every: Some(60),
    };
    let integration = read(&build(&spec, "custom-jobs").unwrap()).unwrap();
    assert_eq!(integration.every, Some(60));
    let lines = run(&integration, &custom_target(&address), None, 0)
        .await
        .unwrap();
    assert_eq!(lines.len(), 8);
    assert_eq!(lines[0].main, "Job 1");
    assert_eq!(lines[0].sub, "State: ok · Took: 1");
}

#[tokio::test]
async fn a_custom_api_that_answers_something_else_says_so_and_shows_nothing_made_up() {
    use crate::integrations::custom::{How, SignIn, Spec, Value1, build};
    let spec = Spec {
        name: "Odd".into(),
        sign_in: SignIn::None,
        sign_in_name: String::new(),
        path: "/x".into(),
        rows: String::new(),
        values: vec![Value1 {
            label: "Users".into(),
            path: "data.users".into(),
            how: How::Whole,
        }],
        every: None,
    };
    let integration = read(&build(&spec, "custom-odd").unwrap()).unwrap();
    for answer in [
        r#"{"other": 1}"#,
        r#"not json"#,
        r#"[1,2]"#,
        r#"{"data": {"users": "many"}}"#,
    ] {
        let (address, _seen) = recording_app(answer).await;
        assert!(
            run(&integration, &custom_target(&address), None, 0)
                .await
                .is_err(),
            "{answer}"
        );
    }
}

fn sheet_file(privacy: Value, find: Option<Value>, reads: bool) -> String {
    let mut file = serde_json::json!({
        "format": 1, "key": "x-test", "name": "X", "version": "1",
        "sign_in": {"style": "none"},
        "privacy": privacy,
    });
    if let Some(find) = find {
        file["find"] = find;
    }
    if reads {
        file["reads"] = serde_json::json!([{"path": "/a", "lines": [{"main": ["w"]}]}]);
        file["words"] = serde_json::json!({"w": "{n}"});
    }
    file.to_string()
}

fn good_sheet() -> Value {
    serde_json::json!({
        "records": ["It records what each person played."],
        "why": "To show what was watched.",
        "how_long": "Kept until the admin deletes it.",
        "member_accounts": true,
        "evidence": ["x-test#doc-1"]
    })
}

#[test]
fn a_sheet_with_no_evidence_is_refused() {
    let mut sheet = good_sheet();
    assert!(read_any(sheet_file(sheet.clone(), None, true).as_bytes()).is_ok());
    sheet["evidence"] = serde_json::json!([]);
    assert!(read_any(sheet_file(sheet.clone(), None, true).as_bytes()).is_err());
    sheet["evidence"] = serde_json::json!(["no-hash-here"]);
    assert!(read_any(sheet_file(sheet, None, true).as_bytes()).is_err());
}

#[test]
fn a_record_without_a_full_stop_is_refused() {
    let mut sheet = good_sheet();
    sheet["records"] = serde_json::json!(["It records what each person played"]);
    assert!(read_any(sheet_file(sheet, None, true).as_bytes()).is_err());
    let mut sheet = good_sheet();
    sheet["records"] = serde_json::json!([]);
    assert!(read_any(sheet_file(sheet, None, true).as_bytes()).is_err());
    let mut sheet = good_sheet();
    sheet["why"] = serde_json::json!("x".repeat(210) + ".");
    assert!(read_any(sheet_file(sheet, None, true).as_bytes()).is_err());
}

#[test]
fn a_recognise_only_file_needs_images_and_a_sheet() {
    let find = serde_json::json!({"images": ["example/x"]});
    let only = read_any(sheet_file(good_sheet(), Some(find.clone()), false).as_bytes()).unwrap();
    assert!(only.recognise_only());
    // No images, or no sheet, is refused.
    assert!(read_any(sheet_file(good_sheet(), None, false).as_bytes()).is_err());
    assert!(
        read_any(
            sheet_file(good_sheet(), Some(serde_json::json!({"images": []})), false).as_bytes()
        )
        .is_err()
    );
    let no_sheet = serde_json::json!({
        "format": 1, "key": "x-test", "name": "X", "version": "1",
        "sign_in": {"style": "none"}, "find": find
    })
    .to_string();
    assert!(read_any(no_sheet.as_bytes()).is_err());
}

#[test]
fn an_unknown_field_in_a_sheet_is_refused() {
    let mut sheet = good_sheet();
    sheet["secret_plan"] = serde_json::json!("x");
    assert!(read_any(sheet_file(sheet, None, true).as_bytes()).is_err());
}

#[test]
fn only_a_built_in_file_may_carry_a_sheet() {
    // A plugin's or a custom file is read with `read`, which refuses it.
    assert!(read(sheet_file(good_sheet(), None, true).as_bytes()).is_err());
}

#[test]
fn every_shipped_sheet_passes_the_check() {
    for (key, text) in BUILT_IN {
        let found = read_any(text.as_bytes()).unwrap();
        if let Some(sheet) = &found.privacy {
            assert!(!sheet.evidence.is_empty(), "{key}");
        }
    }
}

/// Stage 5: what an invite chose is read back from the app, changed in the
/// account's own policy and sent, and nothing the file did not name is touched.
#[tokio::test]
async fn jellyfin_options_change_only_the_named_policy_fields() {
    let jellyfin = built_in("jellyfin").unwrap();
    let (target, seen) = scripted_app(|request| {
        if request.starts_with("GET /Library/VirtualFolders") {
            (
                "200 OK",
                r#"[{"Name":"Movies","ItemId":"aa11"},{"Name":"Shows","ItemId":"bb22"}]"#.into(),
            )
        } else if request.starts_with("GET /Users/u1") {
            ("200 OK", r#"{"Id":"u1","Policy":{"IsAdministrator":false,"EnableContentDownloading":true,"EnableLiveTvAccess":true,"MaxActiveSessions":0,"EnableAllFolders":true,"EnabledFolders":[]}}"#.into())
        } else {
            ("204 No Content", String::new())
        }
    })
    .await;
    let libraries = read_libraries(&jellyfin, &target, "k").await.unwrap();
    assert_eq!(
        libraries,
        vec![
            ("Movies".to_string(), "aa11".to_string()),
            ("Shows".to_string(), "bb22".to_string())
        ]
    );
    let chosen = vec![
        ("downloads".to_string(), "0".to_string()),
        ("sessions".to_string(), "2".to_string()),
        // Not a choice the file names, and a library the app does not list.
        ("is_admin".to_string(), "1".to_string()),
        ("libraries".to_string(), "aa11,evil".to_string()),
    ];
    apply_options(&jellyfin, &target, "k", "u1", &chosen)
        .await
        .unwrap();
    let seen = seen.lock().unwrap().clone();
    let post = seen
        .iter()
        .find(|request| request.starts_with("POST /Users/u1/Policy"))
        .expect("the policy is sent");
    let body: serde_json::Value =
        serde_json::from_str(post.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["EnableContentDownloading"], false);
    assert_eq!(body["MaxActiveSessions"], 2);
    assert_eq!(body["EnableAllFolders"], false);
    assert_eq!(body["EnabledFolders"], serde_json::json!(["aa11"]));
    assert_eq!(body["EnableLiveTvAccess"], true);
    assert_eq!(body["IsAdministrator"], false);
}

#[test]
fn only_built_in_files_may_read_a_token_from_a_text_answer() {
    let file = |text_token: &str| {
        format!(
            r#"{{"format":1,"key":"t","name":"T","version":"1","needs_key":true,
            "sign_in":{{"style":"form","path":"/login","text_token":{text_token}}},
            "reads":[{{"path":"/x","lines":[{{"main":["w"]}}]}}],"words":{{"w":"{{a|count}}"}},"actions":[]}}"#
        )
    };
    let good =
        file(r#"{"line":"Auth","header":"Authorization","value":"GoogleLogin auth={token}"}"#);
    // A plugin's file may not (it would reach the header an app trusts).
    assert!(read(good.as_bytes()).is_err());
    assert!(read_any(good.as_bytes()).is_ok());
    // Even a built-in file is refused when the header is one Bottleship owns,
    // the value has no `{token}` or two, the line's name is odd, or the file
    // holds a word it doesn't know.
    for odd in [
        r#"{"line":"Auth","header":"Host"}"#,
        r#"{"line":"Auth","header":"Authorization","value":"no token here"}"#,
        r#"{"line":"Auth","header":"Authorization","value":"{token} {token}"}"#,
        r#"{"line":"a b","header":"Authorization"}"#,
        r#"{"line":"Auth","header":"Authorization","extra":1}"#,
    ] {
        assert!(read_any(file(odd).as_bytes()).is_err(), "{odd}");
    }
}

/// A pretend Mastodon (#525): the server's own page for anyone with the
/// key; the two admin lists only with `admin` reads.
async fn pretend_mastodon(admin: bool) -> Target {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let mut buffer = vec![0u8; 16384];
            let n = tcp.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).to_string();
            let first = request.lines().next().unwrap_or("").to_string();
            let known = request
                .to_ascii_lowercase()
                .contains("authorization: bearer social-key-31415");
            let (status, body) = if !known {
                ("401 Unauthorized", "{}")
            } else if first.starts_with("GET /api/v2/instance ") {
                (
                    "200 OK",
                    r#"{"version":"5.0.4","usage":{"users":{"active_month":1234}}}"#,
                )
            } else if !admin {
                ("403 Forbidden", "{}")
            } else if first.starts_with("GET /api/v1/admin/reports?resolved=false") {
                ("200 OK", r#"[{"id":"1"},{"id":"2"}]"#)
            } else if first.starts_with("GET /api/v2/admin/accounts?status=pending") {
                ("200 OK", r#"[{"id":"9"}]"#)
            } else {
                ("404 Not Found", "{}")
            };
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = tcp.write_all(reply.as_bytes()).await;
        }
    });
    Target {
        address: crate::fetch::AppAddress::parse_connection(&format!("http://127.0.0.1:{port}"))
            .unwrap(),
        trusted: None,
    }
}

#[tokio::test]
async fn the_mastodon_tiles_read_what_their_key_may() {
    let plain = read_any(include_str!("../../integrations/mastodon.json").as_bytes()).unwrap();
    let admin =
        read_any(include_str!("../../integrations/mastodon-admin.json").as_bytes()).unwrap();
    let key = Some("social-key-31415");

    // Working.
    let target = pretend_mastodon(true).await;
    let lines = run(&admin, &target, key, 0).await.unwrap();
    let shown: Vec<(&str, &str)> = lines
        .iter()
        .map(|line| (line.main.as_str(), line.sub.as_str()))
        .collect();
    assert_eq!(
        shown,
        vec![
            ("5.0.4", "Mastodon · 1,234 active this month"),
            ("2", "Reports waiting"),
            ("1", "Sign-ups waiting"),
        ]
    );

    // A wrong key.
    assert!(matches!(
        run(&plain, &target, Some("wrong-key-2718"), 0).await,
        Err(Problem::Refused)
    ));

    // A key without the admin reads: the plain tile works, the other says so.
    let target = pretend_mastodon(false).await;
    assert_eq!(run(&plain, &target, key, 0).await.unwrap().len(), 1);
    assert!(matches!(
        run(&admin, &target, key, 0).await,
        Err(Problem::Refused)
    ));

    // The server is down.
    let port = {
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        gone.local_addr().unwrap().port()
    };
    let target = Target {
        address: crate::fetch::AppAddress::parse_connection(&format!("http://127.0.0.1:{port}"))
            .unwrap(),
        trusted: None,
    };
    assert!(matches!(
        run(&plain, &target, key, 0).await,
        Err(Problem::Unreachable(_))
    ));
}

/// Every app, the library's too, says what its forms ask for.
#[test]
fn every_app_says_what_it_asks_for() {
    let library = [
        include_str!("../../library/adguardhome/integrations/adguardhome.json"),
        include_str!("../../library/bazarr/integrations/bazarr.json"),
        include_str!("../../library/evershop/integrations/evershop.json"),
        include_str!("../../library/transmission/integrations/transmission.json"),
    ];
    let files = BUILT_IN.iter().map(|(_, text)| *text).chain(library);
    let mut two = Vec::new();
    for text in files {
        let app = read_any(text.as_bytes()).unwrap();
        let ask = app.ask.as_ref();
        assert!(ask.is_some(), "{} doesn't say what it asks for", app.key);
        let ask = ask.cloned().unwrap_or_default();
        // Nothing to type means nothing is sent and none is required.
        if ask.boxes.is_empty() {
            assert!(!app.needs_key, "{}", app.key);
            assert!(matches!(app.sign_in, SignIn::None), "{}", app.key);
        } else {
            assert!(!ask.hint.is_empty(), "{} says where to find it", app.key);
        }
        if ask.optional {
            assert!(!app.needs_key, "{}", app.key);
        }
        if ask.boxes.len() == 2 {
            two.push(app.key);
        }
    }
    two.sort_unstable();
    assert_eq!(
        two,
        [
            "adguardhome",
            "archiveteam-warrior",
            "evershop",
            "freshrss",
            "frigate",
            "glances",
            "mikrotik",
            "nextcloud",
            "nextcloud-calendar",
            "nzbget",
            "omada",
            "openwrt",
            "opnsense",
            "patchmon",
            "peanut",
            "peertube",
            "prometheus",
            "proxmox",
            "traefik",
            "transmission",
            "unifi",
            "wazuh",
        ]
    );
}

/// Where two ways work, a key saved as `name:password` before keeps being
/// sent that way, and one without a colon is sent the app's better way.
#[test]
fn a_saved_name_and_password_is_still_sent_as_one() {
    for (kind, password_way, key_way) in [
        (
            "qbittorrent",
            "POST /api/v2/auth/login (a form), then its cookie",
            "Authorization: Bearer",
        ),
        ("gluetun", "Authorization: Basic", "header X-API-Key"),
        ("wud", "Authorization: Basic", "Authorization: Bearer"),
        ("grafana", "Authorization: Basic", "Authorization: Bearer"),
    ] {
        let app = built_in(kind).unwrap();
        assert_eq!(
            app.signing_in_with("sam:pa:ss").sign_in_shown(),
            password_way,
            "{kind}"
        );
        assert_eq!(
            app.signing_in_with("abc123").sign_in_shown(),
            key_way,
            "{kind}"
        );
        assert_eq!(app.signing_in_with("").sign_in_shown(), key_way, "{kind}");
    }
}

/// Where two ways work, only the name and password way takes a password's
/// characters; the other goes into a header and stays plain.
#[test]
fn a_key_with_a_second_way_is_still_a_plain_key() {
    for kind in [
        "gluetun",
        "grafana",
        "komga",
        "paperless-ngx",
        "pfsense",
        "qbittorrent",
        "wud",
    ] {
        let app = built_in(kind).unwrap();
        assert!(app.signing_in_with("sam:pa ss").key_is_password(), "{kind}");
        assert!(!app.signing_in_with("abc 123").key_is_password(), "{kind}");
    }
}

/// A custom app's file as the first 0.0.7 nightly stored it, byte for byte:
/// it still reads, and its saved `name:password` is sent as before.
const FIRST_NIGHTLY_CUSTOM: &str = r#"{"actions":[],"format":1,"key":"custom-my-thing","name":"My Thing","name_and_password":{},"needs_key":true,"reads":[{"lines":[{"main":["v0"],"needed":true}],"path":"/stats"}],"sign_in":{"style":"basic"},"version":"1.0.0","words":{"v0":"Count: {count|string}"}}"#;

#[test]
fn a_file_from_the_first_nightly_of_0_0_7_still_reads() {
    let app = read(FIRST_NIGHTLY_CUSTOM.as_bytes()).unwrap();
    assert_eq!(app.ask.as_ref().unwrap().boxes, ["User name", "Password"]);
    assert_eq!(app.login(), Some(Login::NameAndPassword));
    assert_eq!(
        app.signing_in_with("sam:pa:ss").sign_in_shown(),
        "Authorization: Basic"
    );
    // With the labels a plugin's file could give them.
    let labelled = FIRST_NIGHTLY_CUSTOM.replace(
        r#""name_and_password":{}"#,
        r#""name_and_password":{"name_label":"Email","hint":"Yours."}"#,
    );
    let ask = read(labelled.as_bytes()).unwrap().ask.unwrap();
    assert_eq!(ask.boxes, ["Email", "Password"]);
    assert_eq!(ask.hint, "Yours.");
}

/// A library app installed before 0.0.7 gets the boxes Bottleship's own file
/// says, unless it signs in another way.
#[test]
fn an_installed_library_app_gets_its_boxes() {
    for (key, text) in LIBRARY_FILES {
        let own = read_any(text.as_bytes()).unwrap();
        let mut file: serde_json::Value = serde_json::from_str(text).unwrap();
        file.as_object_mut().unwrap().remove("ask");
        let mut old = read_any(file.to_string().as_bytes()).unwrap();
        old.borrow_ask();
        assert_eq!(
            old.ask.map(|ask| ask.boxes),
            own.ask.map(|ask| ask.boxes),
            "{key}"
        );
    }
    let theirs = FIRST_NIGHTLY_CUSTOM
        .replace("custom-my-thing", "bazarr")
        .replace(r#""name_and_password":{},"#, "")
        .replace(r#""style":"basic""#, r#""style":"bearer""#);
    let mut other = read(theirs.as_bytes()).unwrap();
    other.borrow_ask();
    assert!(other.ask.is_none());
}

/// A second way to sign in is for built-in files only.
#[test]
fn an_uploaded_file_cant_offer_a_second_way() {
    let file = BUILT_IN
        .iter()
        .find(|(key, _)| *key == "grafana")
        .map(|(_, text)| *text)
        .unwrap();
    assert!(read(file.as_bytes()).is_err_and(|why| why.0.contains("second way")));
}
