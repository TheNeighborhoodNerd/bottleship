//! Talking to Jellyfin, against a pretend Jellyfin on a free local port that
//! answers like Jellyfin 10.x (and 12.4 on dev-box, checked by hand).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;
use crate::auth::{Auth, SecretKey};
use crate::config::Config;

const KEY: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";

/// A pretend Jellyfin. Sam's password is "right"; Robin is disabled.
/// Returns its address and the requests it saw.
async fn fake_jellyfin() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut buffer = vec![0; 16384];
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            log.lock().unwrap().push(request.clone());
            let line = request.lines().next().unwrap_or("").to_string();
            let (status, body) = if line.starts_with("GET /System/Info/Public ") {
                ("200 OK", r#"{"ServerName":"Living room","Version":"10.10.7","ProductName":"Jellyfin Server","Id":"abc"}"#.to_string())
            } else if line.starts_with("POST /Users/AuthenticateByName ") {
                if request.contains(r#""Username":"sam""#) && request.contains(r#""Pw":"right""#) {
                    ("200 OK", r#"{"User":{"Name":"Sam","Id":"5a1f0c0e9b2d4e8f8d6c4b2a19181716","Policy":{"IsAdministrator":true,"IsDisabled":false}},"AccessToken":"tok-123","ServerId":"abc"}"#.to_string())
                } else {
                    ("401 Unauthorized", String::new())
                }
            } else if line.starts_with("GET /Users ") {
                if request.contains(&format!("Token=\"{KEY}\"")) {
                    ("200 OK", r#"[{"Name":"Sam","Id":"5a1f0c0e9b2d4e8f8d6c4b2a19181716","Policy":{"IsAdministrator":true,"IsDisabled":false}},{"Name":"Robin","Id":"6b2a1d0f8c3e5f9a7e5d3c1b0a291817","Policy":{"IsAdministrator":false,"IsDisabled":true}}]"#.to_string())
                } else {
                    ("401 Unauthorized", String::new())
                }
            } else if line.starts_with("POST /Sessions/Logout ") {
                ("204 No Content", String::new())
            } else {
                ("404 Not Found", String::new())
            };
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    });
    (address, seen)
}

/// Something on a port that isn't Jellyfin: it answers garbage.
async fn not_jellyfin() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = vec![0; 4096];
            let _ = socket.read(&mut buffer).await;
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nnot json!")
                .await;
        }
    });
    address
}

fn at(address: &str) -> AppAddress {
    AppAddress::parse(address).unwrap()
}

#[tokio::test]
async fn the_right_password_gives_the_jellyfin_user_and_signs_out_again() {
    let (address, seen) = fake_jellyfin().await;
    let user = authenticate(&at(&address), "sam", "right").await.unwrap();
    assert_eq!(user.id, "5a1f0c0e9b2d4e8f8d6c4b2a19181716");
    assert_eq!(user.name, "Sam");
    assert!(user.is_admin);
    // Jellyfin's session is ended just after (not waited for).
    for _ in 0..100 {
        if seen.lock().unwrap().len() >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let seen = seen.lock().unwrap().clone();
    // It said who it is, the way Jellyfin asks.
    assert!(
        // Header names don't depend on case (Bottleship's client sends lower case).
        seen[0].contains("authorization: MediaBrowser Client=\"Bottleship\""),
        "{}",
        seen[0]
    );
    // And Jellyfin's own session is ended at once: Bottleship keeps its own.
    assert!(
        seen.iter()
            .any(|r| r.starts_with("POST /Sessions/Logout ") && r.contains("Token=\"tok-123\""))
    );
}

#[tokio::test]
async fn a_wrong_password_is_told_apart_from_an_unreachable_server() {
    let (address, _) = fake_jellyfin().await;
    assert_eq!(
        authenticate(&at(&address), "sam", "wrong")
            .await
            .unwrap_err(),
        JellyfinError::WrongPassword
    );
    assert!(matches!(
        authenticate(&at("http://127.0.0.1:9"), "sam", "right")
            .await
            .unwrap_err(),
        JellyfinError::Unreachable(_)
    ));
}

#[tokio::test]
async fn names_and_passwords_with_quotes_are_sent_safely() {
    let (address, seen) = fake_jellyfin().await;
    let _ = authenticate(&at(&address), "sam\",\"Pw\":\"right", "x\"y\\z").await;
    let request = seen.lock().unwrap()[0].clone();
    assert!(
        request.contains(r#""Username":"sam\",\"Pw\":\"right""#),
        "{request}"
    );
}

#[tokio::test]
async fn something_that_isnt_jellyfin_is_said_to_be_so() {
    let address = not_jellyfin().await;
    assert_eq!(
        check(&at(&address)).await.unwrap_err(),
        JellyfinError::NotJellyfin
    );
    assert_eq!(
        authenticate(&at(&address), "sam", "right")
            .await
            .unwrap_err(),
        JellyfinError::NotJellyfin
    );
}

#[tokio::test]
async fn check_names_the_server_and_users_need_the_key() {
    let (address, _) = fake_jellyfin().await;
    let info = check(&at(&address)).await.unwrap();
    assert_eq!(info.name, "Living room");
    assert_eq!(info.version, "10.10.7");
    let everyone = users(&at(&address), KEY).await.unwrap();
    assert_eq!(everyone.len(), 2);
    assert!(everyone[1].disabled && !everyone[1].is_admin);
    assert_eq!(
        users(&at(&address), "wrong").await.unwrap_err(),
        JellyfinError::KeyRefused
    );
}

#[tokio::test]
async fn the_api_key_is_sealed_and_settings_can_be_forgotten() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::db::open(&Config::with_data_dir(dir.path()))
        .await
        .unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    let jellyfin = Jellyfin::new(db, auth.jellyfin_sealer());
    assert!(jellyfin.connection().await.unwrap().is_none());
    jellyfin
        .save("http://jellyfin.lan:8096", Some(KEY.into()))
        .await
        .unwrap();
    let (address, key) = jellyfin.connection().await.unwrap().unwrap();
    assert_eq!(address.host, "jellyfin.lan");
    assert_eq!(key.as_deref(), Some(KEY));
    let stored = std::fs::read(dir.path().join("bottleship.db")).unwrap();
    assert!(!stored.windows(KEY.len()).any(|w| w == KEY.as_bytes()));
    // Saving without a key keeps it; a bad address is refused.
    jellyfin
        .save("http://jellyfin.lan:8096", None)
        .await
        .unwrap();
    assert_eq!(
        jellyfin.connection().await.unwrap().unwrap().1.as_deref(),
        Some(KEY)
    );
    assert_eq!(
        jellyfin
            .save("https://jellyfin.example", None)
            .await
            .unwrap_err(),
        JellyfinError::BadAddress
    );
    jellyfin.forget().await.unwrap();
    assert!(jellyfin.connection().await.unwrap().is_none());
}
