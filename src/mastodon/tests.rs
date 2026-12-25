#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;
use std::sync::{Arc, Mutex};

type Got = Arc<Mutex<Vec<String>>>;

/// A made-up Mastodon that answers each post with `status` (a list, one for
/// each request in turn; the last repeats) and keeps what it was sent.
async fn pretend(statuses: Vec<u16>) -> (String, Got) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let got: Got = Arc::default();
    let keep = Arc::clone(&got);
    tokio::spawn(async move {
        let mut turn = 0usize;
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buffer = vec![0u8; 8192];
            let read = stream.read(&mut buffer).await.unwrap_or(0);
            keep.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buffer[..read]).to_string());
            let status = statuses[turn.min(statuses.len() - 1)];
            turn += 1;
            let body = if status < 300 {
                r#"{"url":"https://social.example/@bottleship/1"}"#
            } else {
                "{}"
            };
            let reply = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes()).await;
        }
    });
    (base, got)
}

fn poster(base: &str) -> Poster {
    Poster {
        base: base.to_string(),
        token: "tok123".into(),
    }
}

#[tokio::test]
async fn a_post_goes_out_public_with_the_key_and_one_idempotency_number() {
    let (base, got) = pretend(vec![200]).await;
    let url = post(&poster(&base), "Back at 5 & maybe 6", "42")
        .await
        .unwrap();
    assert_eq!(url, "https://social.example/@bottleship/1");
    let got = got.lock().unwrap();
    assert_eq!(got.len(), 1);
    let request = got[0].to_ascii_lowercase();
    assert!(request.starts_with("post /api/v1/statuses "), "{request}");
    assert!(
        request.contains("authorization: bearer tok123"),
        "{request}"
    );
    assert!(
        request.contains("idempotency-key: bottleship-announcement-42"),
        "{request}"
    );
    assert!(request.contains("visibility=public"), "{request}");
    assert!(
        request.contains("status=back%20at%205%20%26%20maybe%206"),
        "{request}"
    );
}

#[tokio::test]
async fn a_retry_is_the_same_post() {
    let (base, got) = pretend(vec![500, 200]).await;
    assert!(post(&poster(&base), "Hello", "7").await.is_ok());
    let got = got.lock().unwrap();
    assert_eq!(got.len(), 2);
    let key = |text: &str| {
        text.lines()
            .find(|line| line.to_ascii_lowercase().starts_with("idempotency-key"))
            .unwrap()
            .to_string()
    };
    assert_eq!(key(&got[0]), key(&got[1]));
}

#[test]
fn a_new_notice_with_an_old_number_is_a_new_post() {
    assert_eq!(once(7, 100), once(7, 100));
    assert_ne!(once(7, 100), once(7, 160));
    assert_ne!(once(7, 100), once(71, 0));
}

#[tokio::test]
async fn the_reasons_are_told_plainly() {
    let (base, _) = pretend(vec![401]).await;
    assert_eq!(post(&poster(&base), "x", "1").await, Err(Trouble::Key));
    let (base, _) = pretend(vec![403]).await;
    assert_eq!(post(&poster(&base), "x", "1").await, Err(Trouble::Key));
    let (base, _) = pretend(vec![429]).await;
    assert_eq!(post(&poster(&base), "x", "1").await, Err(Trouble::SlowDown));
    // A stopped Mastodon behind its proxy (tried for real, 2026-12-24).
    let (base, _) = pretend(vec![502]).await;
    assert_eq!(
        post(&poster(&base), "x", "1").await,
        Err(Trouble::Unreachable)
    );
    let (base, _) = pretend(vec![500]).await;
    assert_eq!(post(&poster(&base), "x", "1").await, Err(Trouble::Other));
    let long = "a".repeat(MAX_POST_CHARS + 1);
    assert_eq!(
        post(&poster(&base), &long, "1").await,
        Err(Trouble::TooLong)
    );
    let gone = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port())
    };
    assert_eq!(
        post(&poster(&gone), "x", "1").await,
        Err(Trouble::Unreachable)
    );
    for trouble in [
        Trouble::Key,
        Trouble::SlowDown,
        Trouble::TooLong,
        Trouble::Unreachable,
        Trouble::Other,
    ] {
        assert_eq!(Trouble::from_code(trouble.code()), Some(trouble));
    }
}

#[test]
fn the_key_is_kept_sealed_and_the_address_is_a_server() {
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut db).unwrap();
    let sealer = GitSealer::for_tests();
    assert_eq!(shown(&db).unwrap(), None);
    assert!(save(&db, &sealer, "https://social.example", "secret-key", 5).unwrap());
    assert_eq!(
        shown(&db).unwrap().as_deref(),
        Some("https://social.example")
    );
    let stored: Vec<u8> = db
        .query_row("SELECT sealed FROM mastodon_poster", [], |row| row.get(0))
        .unwrap();
    assert!(!String::from_utf8_lossy(&stored).contains("secret-key"));
    let opened = opened(&db, &sealer).unwrap().unwrap();
    assert_eq!(opened.token, "secret-key");
    assert!(!format!("{opened:?}").contains("secret-key"));
    remove(&db).unwrap();
    assert_eq!(shown(&db).unwrap(), None);
    assert_eq!(
        clean_address(" https://social.example/ ").as_deref(),
        Some("https://social.example")
    );
    assert_eq!(clean_address("https://social.example/@me"), None);
    assert_eq!(
        clean_address("http://social.example"),
        None,
        "no plain http over the internet"
    );
}
