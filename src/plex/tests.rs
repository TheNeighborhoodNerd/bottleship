//! Talking to plex.tv, against a pretend plex.tv on a free local port that
//! answers like the real one did on 2026-11-15 (checked by hand).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;
use crate::auth::{Auth, SecretKey};
use crate::config::Config;

const OWNER: &str = "owner-token-1";
const FRIEND: &str = "friend-token-1";
const SERVER: &str = "srv-aaaa";

const FRIENDS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<MediaContainer friendlyName="myPlex" identifier="com.plexapp.plugins.myplex" size="4">
  <User id="101" title="robin.c62" username="robin.c62" email="r@example.com" home="0" restricted="0">
    <Server id="1" name="Home" machineIdentifier="srv-aaaa" owned="1" pending="0"/>
  </User>
  <User id="102" title="kit" username="kit" email="k@example.com" home="0" restricted="0">
    <Server id="2" name="Other" machineIdentifier="srv-other" owned="1" pending="0"/>
  </User>
  <User id="103" title="Wren" username="" email="" home="1" restricted="1">
    <Server id="3" name="Home" machineIdentifier="srv-aaaa" owned="1" pending="0"/>
  </User>
  <User id="104" title="sam" username="sam" email="s@example.com" home="0" restricted="0">
    <Server id="4" name="Home" machineIdentifier="srv-aaaa" owned="1" pending="1"/>
  </User>
  <User id="105" title="lee" username="lee" email="l@example.com" home="0" restricted="0"/>
</MediaContainer>"#;

type Seen = Arc<Mutex<Vec<String>>>;

/// A pretend plex.tv. `friends` is what `/api/users` answers.
async fn fake_plex(friends: String) -> (String, Seen) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = vec![0; 16384];
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            log.lock().unwrap().push(request.clone());
            let line = request.lines().next().unwrap_or("").to_string();
            let lower = request.to_lowercase();
            let has = |token: &str| lower.contains(&format!("x-plex-token: {token}"));
            let (status, body) = if line.starts_with("POST /api/v2/pins?strong=true ") {
                (
                    "201 Created",
                    r#"{"id":777,"code":"ABCD1234EFGH5678WXYZ","product":"Bottleship","trusted":false,"clientIdentifier":"x","authToken":null,"expiresIn":900}"#.to_string(),
                )
            } else if line.starts_with("GET /api/v2/pins/777 ") {
                (
                    "200 OK",
                    r#"{"id":777,"code":"ABCD1234EFGH5678WXYZ","authToken":"friend-token-1"}"#
                        .to_string(),
                )
            } else if line.starts_with("GET /api/v2/pins/778 ") {
                (
                    "200 OK",
                    r#"{"id":778,"code":"QQQQ1111","authToken":null}"#.to_string(),
                )
            } else if line.starts_with("GET /api/v2/pins/") {
                ("404 Not Found", r#"{"errors":[]}"#.to_string())
            } else if line.starts_with("GET /api/v2/user ") {
                if has(OWNER) {
                    (
                        "200 OK",
                        r#"{"id":1,"uuid":"u1","username":"morgan","title":"morgan"}"#.to_string(),
                    )
                } else if has(FRIEND) {
                    (
                        "200 OK",
                        r#"{"id":101,"uuid":"u2","username":"robin.c62","title":"robin.c62"}"#
                            .to_string(),
                    )
                } else {
                    (
                        "401 Unauthorized",
                        r#"{"errors":[{"code":1005}]}"#.to_string(),
                    )
                }
            } else if line.starts_with("GET /api/v2/resources ") {
                if has(OWNER) {
                    (
                        "200 OK",
                        r#"[{"name":"Home","clientIdentifier":"srv-aaaa","owned":true,"provides":"server"},{"name":"Phone","clientIdentifier":"ph","owned":true,"provides":"player,client"},{"name":"Theirs","clientIdentifier":"srv-bbbb","owned":false,"provides":"server"}]"#.to_string(),
                    )
                } else if has(FRIEND) {
                    (
                        "200 OK",
                        r#"[{"name":"Home","clientIdentifier":"srv-aaaa","owned":false,"provides":"server"}]"#.to_string(),
                    )
                } else {
                    ("401 Unauthorized", String::new())
                }
            } else if line.starts_with("GET /api/users ") {
                if has(OWNER) {
                    ("200 OK", friends.clone())
                } else {
                    ("401 Unauthorized", String::new())
                }
            } else {
                ("404 Not Found", String::new())
            };
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    });
    (address, seen)
}

fn client(address: &str) -> Client {
    Client {
        base: Base::plain(address).unwrap(),
    }
}

async fn plex_with(address: &str) -> (Plex, Auth, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let db = crate::db::open(&Config::with_data_dir(folder.path()))
        .await
        .unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    let plex = Plex::for_tests(db, auth.plex_sealer(), address).unwrap();
    (plex, auth, folder)
}

#[tokio::test]
async fn a_pin_is_made_and_read_with_bottleships_name_on_every_call() {
    let (address, seen) = fake_plex(FRIENDS.into()).await;
    let plex = client(&address);
    let pin = plex.create_pin("client-1").await.unwrap();
    assert_eq!((pin.id, pin.code.as_str()), (777, "ABCD1234EFGH5678WXYZ"));
    assert_eq!(pin.token, None);
    let read = plex.read_pin("client-1", 777).await.unwrap();
    assert_eq!(read.token.as_deref(), Some("friend-token-1"));
    assert_eq!(plex.read_pin("client-1", 778).await.unwrap().token, None);
    assert_eq!(
        plex.read_pin("client-1", 999).await,
        Err(PlexError::PinGone)
    );
    let seen = seen.lock().unwrap().join("\n").to_lowercase();
    assert!(seen.contains("x-plex-client-identifier: client-1"));
    assert!(seen.contains("x-plex-product: bottleship"));
    assert!(seen.contains("accept: application/json"));
}

#[tokio::test]
async fn who_is_this_and_which_servers_can_they_see() {
    let (address, _) = fake_plex(FRIENDS.into()).await;
    let plex = client(&address);
    let user = plex.user("c", FRIEND).await.unwrap();
    assert_eq!(
        user,
        PlexUser {
            id: 101,
            username: "robin.c62".into()
        }
    );
    assert_eq!(plex.user("c", "bad").await, Err(PlexError::TokenRefused));
    let owner = plex.servers("c", OWNER).await.unwrap();
    // Only servers, not phones; owned and shared are told apart.
    assert_eq!(owner.len(), 2);
    assert!(owner.iter().any(|s| s.id == SERVER && s.owned));
    assert!(owner.iter().any(|s| s.id == "srv-bbbb" && !s.owned));
    let friend = plex.servers("c", FRIEND).await.unwrap();
    assert_eq!(friend.len(), 1);
    assert!(!friend[0].owned);
}

#[tokio::test]
async fn the_friends_list_keeps_only_accepted_shares_of_that_server() {
    let (address, _) = fake_plex(FRIENDS.into()).await;
    let people = client(&address)
        .shared_with("c", OWNER, SERVER)
        .await
        .unwrap();
    // Robin only: Kit has another server, Wren has no login of her own,
    // Sam hasn't accepted, Lee has no servers.
    assert_eq!(
        people,
        vec![PlexUser {
            id: 101,
            username: "robin.c62".into()
        }]
    );
    assert_eq!(
        client(&address).shared_with("c", "bad", SERVER).await,
        Err(PlexError::TokenRefused)
    );
}

#[test]
fn broken_or_odd_friends_xml_is_refused_or_skipped() {
    assert_eq!(shared_from_xml("not xml", "s"), None);
    assert_eq!(shared_from_xml("<Other/>", "s"), None);
    assert_eq!(shared_from_xml("<MediaContainer><User id=\"1\"", "s"), None);
    // No id, or an id that isn't a number: not a list Bottleship understands.
    assert_eq!(
        shared_from_xml(
            "<MediaContainer><User username=\"a\"/></MediaContainer>",
            "s"
        ),
        None
    );
    assert_eq!(
        shared_from_xml(
            "<MediaContainer><User id=\"x\" username=\"a\"/></MediaContainer>",
            "s"
        ),
        None
    );
    assert_eq!(shared_from_xml("<MediaContainer/>", "s"), Some(Vec::new()));
    // A document type (the classic way to blow up an XML reader) is refused.
    let bomb = "<?xml version=\"1.0\"?><!DOCTYPE a [<!ENTITY x \"yyyy\">]><MediaContainer>&x;</MediaContainer>";
    assert_eq!(shared_from_xml(bomb, "s"), None);
}

#[test]
fn a_friends_list_with_too_many_parts_is_refused() {
    let mut xml = String::from("<MediaContainer>");
    for n in 0..(MAX_XML_NODES + 10) {
        xml.push_str(&format!("<User id=\"{n}\" username=\"u{n}\"/>"));
    }
    xml.push_str("</MediaContainer>");
    assert_eq!(shared_from_xml(&xml, "s"), None);
}

/// Something on a port that answers `body` to anything, to test refusals.
async fn answers(body: Vec<u8>, status: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = vec![0; 4096];
            let _ = socket.read(&mut buffer).await;
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(&body).await;
        }
    });
    address
}

#[tokio::test]
async fn garbage_and_server_errors_are_not_plex() {
    let garbage = answers(b"not json!".to_vec(), "200 OK").await;
    assert_eq!(
        client(&garbage).user("c", OWNER).await,
        Err(PlexError::NotPlex)
    );
    assert_eq!(
        client(&garbage).create_pin("c").await,
        Err(PlexError::NotPlex)
    );
    let broken = answers(b"{}".to_vec(), "500 Oops").await;
    assert_eq!(
        client(&broken).servers("c", OWNER).await,
        Err(PlexError::NotPlex)
    );
    // The JSON is JSON, but isn't a PIN (no code), or has a code that
    // would break a web address.
    let odd = answers(br#"{"id":1,"code":"a&b=c"}"#.to_vec(), "200 OK").await;
    assert_eq!(client(&odd).create_pin("c").await, Err(PlexError::NotPlex));
}

#[tokio::test]
async fn an_answer_bigger_than_the_cap_is_refused() {
    let big = answers(vec![b' '; MAX_ANSWER_BYTES + 10], "200 OK").await;
    assert_eq!(client(&big).user("c", OWNER).await, Err(PlexError::NotPlex));
    // The friends list has a bigger cap, but not endless.
    let huge = answers(vec![b' '; MAX_FRIENDS_BYTES + 10], "200 OK").await;
    assert_eq!(
        client(&huge).shared_with("c", OWNER, SERVER).await,
        Err(PlexError::NotPlex)
    );
}

#[tokio::test]
async fn nothing_listening_is_unreachable_not_a_refusal() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    drop(listener);
    assert!(matches!(
        client(&address).user("c", OWNER).await,
        Err(PlexError::Unreachable(_))
    ));
}

#[tokio::test]
async fn a_token_with_a_line_break_is_never_sent() {
    let (address, seen) = fake_plex(FRIENDS.into()).await;
    assert_eq!(
        client(&address).user("c", "a\r\nX-Evil: 1").await,
        Err(PlexError::BadValue)
    );
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn the_sign_in_link_names_bottleship_and_encodes_the_forward_address() {
    let link = sign_in_link(
        "cid 1",
        "CODE9",
        "http://bottleship.lan:8585/login/plex/back",
    );
    assert_eq!(
        link,
        "https://app.plex.tv/auth#?clientID=cid%201&code=CODE9&forwardUrl=http%3A%2F%2Fbottleship%2Elan%3A8585%2Flogin%2Fplex%2Fback&context%5Bdevice%5D%5Bproduct%5D=Bottleship"
    );
}

#[tokio::test]
async fn the_client_id_is_made_once_and_kept() {
    let (plex, _auth, _folder) = plex_with("http://127.0.0.1:1").await;
    let first = plex.client_id().await.unwrap();
    assert_eq!(first.len(), 32);
    assert_eq!(plex.client_id().await.unwrap(), first);
}

#[tokio::test]
async fn connecting_keeps_the_token_sealed_and_chooses_only_an_owned_server() {
    let (address, _) = fake_plex(FRIENDS.into()).await;
    let (plex, _auth, _folder) = plex_with(&address).await;
    assert!(!plex.is_connected().await);
    assert_eq!(plex.owned_servers().await, Err(PlexError::NotConnected));
    plex.save_owner_token(OWNER).await.unwrap();
    let servers = plex.owned_servers().await.unwrap();
    assert_eq!(servers.len(), 1);
    // A server only shared with the admin, or one made up, is refused.
    assert_eq!(
        plex.choose_server("srv-bbbb").await,
        Err(PlexError::NoSuchServer)
    );
    assert_eq!(
        plex.choose_server("nonsense").await,
        Err(PlexError::NoSuchServer)
    );
    assert!(!plex.is_connected().await);
    let chosen = plex.choose_server(SERVER).await.unwrap();
    assert_eq!(chosen.name, "Home");
    assert!(plex.is_connected().await);
    let (user, _) = plex.check().await.unwrap();
    assert_eq!(user.username, "morgan");
    assert_eq!(plex.shared_people().await.unwrap().len(), 1);
    // The token is not in the database as text.
    let stored: Vec<u8> = plex
        .db
        .call(|c| {
            c.query_row("SELECT sealed_owner_token FROM plex_settings", [], |r| {
                r.get(0)
            })
        })
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&stored).contains(OWNER));
    // A different account's token forgets the chosen server.
    plex.save_owner_token(OWNER).await.unwrap();
    assert!(!plex.is_connected().await);
    plex.choose_server(SERVER).await.unwrap();
    plex.forget().await.unwrap();
    assert!(!plex.is_connected().await);
    assert_eq!(plex.shared_people().await, Err(PlexError::NotConnected));
}

#[tokio::test]
async fn a_pin_belongs_to_one_browser_one_purpose_and_fifteen_minutes() {
    let (address, _) = fake_plex(FRIENDS.into()).await;
    let (plex, _auth, _folder) = plex_with(&address).await;
    let now = 1_800_000_000;
    let started = plex.start_pin(Purpose::SignIn, None, now).await.unwrap();
    assert_eq!(started.code, "ABCD1234EFGH5678WXYZ");
    let mine = started.browser_token.clone();
    let waiting = plex.waiting(&mine, Purpose::SignIn, now + 5).await.unwrap();
    assert_eq!(waiting.as_ref().map(|w| w.pin_id), Some(777));
    // Another browser (another cookie) has nothing waiting.
    assert_eq!(
        plex.waiting("someone else", Purpose::SignIn, now + 5)
            .await
            .unwrap(),
        None
    );
    // The same browser can't use it for another purpose.
    assert_eq!(
        plex.waiting(&mine, Purpose::Connect, now + 5)
            .await
            .unwrap(),
        None
    );
    // Out of time.
    assert_eq!(
        plex.waiting(&mine, Purpose::SignIn, now + PIN_SECONDS)
            .await
            .unwrap(),
        None
    );
    // Approved: the token comes from plex.tv, and isn't stored.
    let token = plex.approved_token(&waiting.unwrap()).await.unwrap();
    assert_eq!(token.as_deref(), Some("friend-token-1"));
    let stored: String = plex
        .db
        .call(|c| {
            c.query_row(
                "SELECT group_concat(code || browser_hash) FROM plex_pins",
                [],
                |r| r.get(0),
            )
        })
        .await
        .unwrap_or_default();
    assert!(!stored.contains("friend-token-1"));
    assert!(plex.drop_pin(&mine).await.unwrap(), "this one used it up");
    // A second request finishing the same PIN (#134): it was already gone.
    assert!(!plex.drop_pin(&mine).await.unwrap());
    assert_eq!(
        plex.waiting(&mine, Purpose::SignIn, now + 6).await.unwrap(),
        None
    );
}

#[tokio::test]
async fn can_use_server_means_owned_or_shared() {
    let (address, _) = fake_plex(FRIENDS.into()).await;
    let (plex, _auth, _folder) = plex_with(&address).await;
    assert!(plex.can_use_server(FRIEND, SERVER).await.unwrap());
    assert!(plex.can_use_server(OWNER, SERVER).await.unwrap());
    assert!(!plex.can_use_server(FRIEND, "srv-bbbb").await.unwrap());
    assert_eq!(
        plex.can_use_server("bad", SERVER).await,
        Err(PlexError::TokenRefused)
    );
}

#[tokio::test]
async fn client_id_and_waiting_read_without_waiting_on_the_writer() {
    let folder = tempfile::tempdir().unwrap();
    let db = crate::db::open(&Config::with_data_dir(folder.path()))
        .await
        .unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    let plex = Plex::new(db.clone(), auth.plex_sealer());
    let first = plex.client_id().await.unwrap();
    let browser_token = "browser-token-1";
    let hash = session_fingerprint(browser_token);
    db.call(move |connection| {
        connection.execute(
            "INSERT INTO plex_pins (browser_hash, pin_id, code, purpose, account_id, made_at)
             VALUES (?1, 777, 'CODE1234', 'sign_in', NULL, 1800000000)",
            [hash],
        )
    })
    .await
    .unwrap();

    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let writer = plex.db.clone();
    let slow_write = tokio::spawn(async move {
        writer
            .call(move |connection| {
                connection.execute(
                    "INSERT INTO settings (key, value) VALUES ('slow-plex', '1')",
                    [],
                )?;
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                Ok(())
            })
            .await
    });
    entered_rx.await.unwrap();

    let result = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        assert_eq!(plex.client_id().await.unwrap(), first);
        assert!(!plex.is_connected().await);
        assert_eq!(
            plex.waiting(browser_token, Purpose::SignIn, 1_800_000_005)
                .await
                .unwrap()
                .map(|w| w.pin_id),
            Some(777)
        );
    })
    .await;

    let _ = release_tx.send(());
    slow_write.await.unwrap().unwrap();
    result.expect("plex reads waited for the writer");
}

#[tokio::test]
async fn a_place_bottleship_never_reads_from_is_refused_before_connecting() {
    // A link-local address (cloud metadata): refused by the shared check, so
    // nothing is sent and nothing waits for a connection.
    let started = std::time::Instant::now();
    let refused = client("http://169.254.169.254:80")
        .call("GET", "/api/v2/user", "id", None, 1024)
        .await;
    assert!(
        matches!(&refused, Err(PlexError::Unreachable(why)) if why.contains("not allowed")),
        "{:?}",
        refused.err()
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}
