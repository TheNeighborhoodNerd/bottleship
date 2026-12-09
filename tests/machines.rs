//! Ghostship's machines (step 44a), end to end: a real Bottleship on a local
//! port and a pretend Ghostship speaking the real protocol over a real
//! WebSocket.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::time::Duration;

use bottleship::auth::{Auth, SecretKey};
use bottleship::config::Config;
use bottleship::db::Db;
use bottleship::web::{AppState, router};
use futures_util::{SinkExt, StreamExt};
use ghostship_proto::{
    Container, FromGhostship, GhostshipIntro, Keypair, PairingCode, Stats, ToGhostship,
};
use tokio_tungstenite::tungstenite::Message;

/// These tests share the process-wide handshake places (all from
/// 127.0.0.1, which may hold only a few at once), so they take turns.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Site {
    _folder: tempfile::TempDir,
    db: Db,
    address: SocketAddr,
}

async fn site_with(key: SecretKey, folder: tempfile::TempDir) -> Site {
    let config = Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth = Auth::new(db.clone(), key);
    let app = router(AppState {
        backups: bottleship::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
        mail: bottleship::mail::Mail::new(
            db.clone(),
            auth.mail_sealer(),
            std::sync::Arc::new(bottleship::mail::Mailbox::default()),
        ),
        jellyfin: bottleship::jellyfin::Jellyfin::new(db.clone(), auth.jellyfin_sealer()),
        plex: bottleship::plex::Plex::new(db.clone(), auth.plex_sealer()),
        oidc: bottleship::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
        visits: bottleship::visits::Visits::new(),
        icons: bottleship::icons::Icons::new(db.clone()),
        updates: bottleship::updates::Updates::new(db.clone()),
        caddy: bottleship::caddy::Caddy::new(db.clone(), Default::default()),
        events: bottleship::events::Events::new(db.clone()),
        library: None,
        db: db.clone(),
        auth,
        home_networks: Vec::new().into(),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    // Bottleship's own connection loop (not axum::serve): it must let the
    // WebSocket take the connection over.
    tokio::spawn(async move {
        bottleship::web::server::serve(listener, app, std::future::pending())
            .await
            .unwrap();
    });
    Site {
        _folder: folder,
        db,
        address,
    }
}

async fn site() -> Site {
    site_with(SecretKey::random().unwrap(), tempfile::tempdir().unwrap()).await
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(site: &Site, path: &str) -> Socket {
    let url = format!("ws://{}/ghostship/{path}", site.address);
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

async fn next(socket: &mut Socket) -> Message {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(message)) => return message,
                other => panic!("the connection ended: {other:?}"),
            }
        }
    })
    .await
    .expect("Bottleship answered in time")
}

/// The next request from Bottleship that isn't a Ping (it sends one first
/// on every connection, and then now and then).
async fn next_request(socket: &mut Socket, channel: &mut ghostship_proto::Channel) -> ToGhostship {
    loop {
        let Message::Binary(sealed) = next(socket).await else {
            panic!("no request")
        };
        let request: ToGhostship = channel.open(&sealed).unwrap();
        if !matches!(request, ToGhostship::Ping(_)) {
            return request;
        }
    }
}

/// Pairs a pretend Ghostship with `code`: its keys, Bottleship's key and
/// the machine id, or Bottleship's refusal.
async fn pair(site: &Site, code: &PairingCode) -> Result<(Keypair, [u8; 32], String), String> {
    let keys = Keypair::generate().unwrap();
    let intro = GhostshipIntro {
        public_key: keys.public.to_vec(),
        hostname: "pi-hole".into(),
        version: "0.1.0".into(),
    };
    let (started, first) = ghostship_proto::pair_start(code, &intro).unwrap();
    let mut socket = open(site, "pair").await;
    socket.send(Message::Binary(first.into())).await.unwrap();
    match next(&mut socket).await {
        Message::Binary(answer) => {
            let intro = started.finish(&answer).map_err(|e| e.to_string())?;
            Ok((
                keys,
                ghostship_proto::key(&intro.public_key).unwrap(),
                intro.machine,
            ))
        }
        Message::Text(why) => Err(why.to_string()),
        other => Err(format!("{other:?}")),
    }
}

async fn add_machine(site: &Site, name: &str) -> (String, PairingCode) {
    let name = name.to_string();
    site.db
        .call(move |db| bottleship::machines::add(db, &name, bottleship::web::now()))
        .await
        .unwrap()
        .unwrap()
}

async fn machine(site: &Site, id: &str) -> bottleship::machines::Machine {
    let id = id.to_string();
    site.db
        .read(move |db| bottleship::machines::get(db, &id))
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn a_ghostship_pairs_connects_reports_and_is_removed() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, code) = add_machine(&site, "Media server").await;

    // A wrong secret with the right id: refused, and counted.
    let wrong = PairingCode::parse(&format!("{}-0000-0000-0000", code.id())).unwrap();
    assert!(pair(&site, &wrong).await.unwrap_err().contains("wrong"));

    let (keys, bottleship_key, machine_id) = pair(&site, &code).await.unwrap();
    assert_eq!(machine_id, id);
    assert!(machine(&site, &id).await.paired);
    // The code is used up.
    assert!(pair(&site, &code).await.is_err());

    // Connect with the paired keys.
    let (started, first) = ghostship_proto::session_start(&id, &keys, &bottleship_key).unwrap();
    let mut socket = open(&site, "connect").await;
    socket.send(Message::Binary(first.into())).await.unwrap();
    let Message::Binary(answer) = next(&mut socket).await else {
        panic!("no answer")
    };
    let mut channel = started.finish(&answer).unwrap();
    let hub = bottleship::machines::Hub::new(site.db.clone());

    let hello = FromGhostship::Hello {
        version: "0.1.0".into(),
        hostname: "pi-hole".into(),
        os: "Linux 6.12".into(),
        arch: "aarch64".into(),
        allowed: vec!["stats".into(), "containers".into()],
        features: Vec::new(),
    };
    let stats = FromGhostship::Stats(Stats {
        at: 1,
        cpu_percent: 12.5,
        cores: 4,
        memory_used: 512,
        memory_total: 1024,
        ..Stats::default()
    });
    let containers = FromGhostship::Containers {
        at: 1,
        containers: vec![Container {
            name: "jellyfin".into(),
            image: "jellyfin/jellyfin:latest".into(),
            state: "running".into(),
            status: "Up 3 hours".into(),
            health: Some("healthy".into()),
            ports: vec!["0.0.0.0:8096->8096/tcp".into()],
        }],
    };
    for message in [hello, stats, containers] {
        socket
            .send(Message::Binary(channel.seal(&message).unwrap().into()))
            .await
            .unwrap();
    }
    // Wait for Bottleship to keep them.
    for _ in 0..50 {
        if machine(&site, &id).await.containers.len() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let seen = machine(&site, &id).await;
    assert!(hub.is_connected(&id));
    assert_eq!(seen.arch, "aarch64");
    assert_eq!(seen.containers[0].name, "jellyfin");
    let id_for_read = id.clone();
    let latest = site
        .db
        .read(move |db| bottleship::machines::latest(db, &id_for_read))
        .await
        .unwrap()
        .unwrap();
    assert!((latest.cpu - 12.5).abs() < 0.01);

    // Removing it tells Ghostship to forget, sealed and fresh.
    let removed = hub.remove(&id).await.unwrap();
    assert_eq!(removed.as_deref(), Some("Media server"));
    let request = next_request(&mut socket, &mut channel).await;
    assert!(matches!(request, ToGhostship::Forget(_)));
    assert!(!hub.is_connected(&id));
}

#[tokio::test]
async fn only_the_paired_key_connects_and_a_reinstall_needs_pairing_again() {
    let _turn = TURN.lock().await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_path_buf();
    let site = site_with(SecretKey::random().unwrap(), folder).await;
    let (id, code) = add_machine(&site, "Pi").await;
    let (keys, bottleship_key, _) = pair(&site, &code).await.unwrap();

    // A stranger claiming to be that machine: refused.
    let stranger = Keypair::generate().unwrap();
    let (_, first) = ghostship_proto::session_start(&id, &stranger, &bottleship_key).unwrap();
    let mut socket = open(&site, "connect").await;
    socket.send(Message::Binary(first.into())).await.unwrap();
    assert!(matches!(
        next(&mut socket).await,
        Message::Text(_) | Message::Close(_)
    ));

    // An unknown machine: told to pair again.
    let (_, first) = ghostship_proto::session_start("nobody-here", &keys, &bottleship_key).unwrap();
    let mut socket = open(&site, "connect").await;
    socket.send(Message::Binary(first.into())).await.unwrap();
    let Message::Text(why) = next(&mut socket).await else {
        panic!("expected a refusal")
    };
    assert!(why.contains("Pair it again"), "{why}");

    // The same data with a new secret key (Bottleship reinstalled): the
    // machine's Ghostship can't connect until it pairs again.
    let other = site_with(
        SecretKey::random().unwrap(),
        tempfile::tempdir_in(path.parent().unwrap()).unwrap(),
    )
    .await;
    let id_copy = id.clone();
    let key = keys.public.to_vec();
    other
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO machines (id, name, ghostship_key, made_at) VALUES (?1, 'Pi', ?2, 1)",
                (id_copy, key),
            )
        })
        .await
        .unwrap();
    let (started, first) = ghostship_proto::session_start(&id, &keys, &bottleship_key).unwrap();
    let mut socket = open(&other, "connect").await;
    socket.send(Message::Binary(first.into())).await.unwrap();
    if let Message::Binary(answer) = next(&mut socket).await {
        assert!(started.finish(&answer).is_err());
    }
}

#[tokio::test]
async fn pairing_is_limited() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (_, code) = add_machine(&site, "Box").await;
    let wrong = PairingCode::parse(&format!("{}-0000-0000-0000", code.id())).unwrap();
    for _ in 0..bottleship::machines::CODE_TRIES {
        assert!(pair(&site, &wrong).await.is_err());
    }
    // The right code no longer works: five wrong tries used it up.
    assert!(pair(&site, &code).await.is_err());
}

#[tokio::test]
async fn a_replayed_connection_start_never_pushes_the_real_ghostship_aside() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, code) = add_machine(&site, "Pi").await;
    let (keys, bottleship_key, _) = pair(&site, &code).await.unwrap();
    let hello = FromGhostship::Hello {
        version: "0.1.0".into(),
        hostname: "pi".into(),
        os: "Linux".into(),
        arch: "aarch64".into(),
        allowed: vec![],
        features: Vec::new(),
    };
    // The real Ghostship connects; an eavesdropper records its first message.
    let (started, recorded) = ghostship_proto::session_start(&id, &keys, &bottleship_key).unwrap();
    let mut real = open(&site, "connect").await;
    real.send(Message::Binary(recorded.clone().into()))
        .await
        .unwrap();
    let Message::Binary(answer) = next(&mut real).await else {
        panic!("no answer")
    };
    let mut channel = started.finish(&answer).unwrap();
    real.send(Message::Binary(channel.seal(&hello).unwrap().into()))
        .await
        .unwrap();
    let hub = bottleship::machines::Hub::new(site.db.clone());
    for _ in 0..50 {
        if hub.is_connected(&id) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(hub.is_connected(&id));

    // The recording, played back: Bottleship answers (it can't tell yet),
    // but the eavesdropper can't send a Hello it accepts, so nothing changes.
    let mut replayed = open(&site, "connect").await;
    replayed
        .send(Message::Binary(recorded.into()))
        .await
        .unwrap();
    let _ = next(&mut replayed).await;
    replayed
        .send(Message::Binary(vec![0u8; 64].into()))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;

    // The real one still gets Bottleship's requests, and its answers count.
    let asking = {
        let hub = hub.clone();
        let id = id.clone();
        tokio::spawn(async move {
            hub.act(&id, ghostship_proto::ContainerAction::Restart, "sonarr")
                .await
        })
    };
    let ToGhostship::Action(asked) = next_request(&mut real, &mut channel).await else {
        panic!("expected an action")
    };
    assert_eq!(asked.container, "sonarr");
    let answer = FromGhostship::Result {
        id: asked.id,
        ok: true,
        message: "restart sonarr".into(),
    };
    real.send(Message::Binary(channel.seal(&answer).unwrap().into()))
        .await
        .unwrap();
    assert_eq!(
        asking.await.unwrap(),
        bottleship::machines::Answer::Done("restart sonarr".into())
    );
}

#[tokio::test]
async fn pairing_again_ends_the_connection_on_the_old_key() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, code) = add_machine(&site, "Box").await;
    let (keys, bottleship_key, _) = pair(&site, &code).await.unwrap();
    let (started, first) = ghostship_proto::session_start(&id, &keys, &bottleship_key).unwrap();
    let mut old = open(&site, "connect").await;
    old.send(Message::Binary(first.into())).await.unwrap();
    let Message::Binary(answer) = next(&mut old).await else {
        panic!("no answer")
    };
    let mut channel = started.finish(&answer).unwrap();
    let hello = FromGhostship::Hello {
        version: "1".into(),
        hostname: "b".into(),
        os: "L".into(),
        arch: "x".into(),
        allowed: vec![],
        features: Vec::new(),
    };
    old.send(Message::Binary(channel.seal(&hello).unwrap().into()))
        .await
        .unwrap();
    let hub = bottleship::machines::Hub::new(site.db.clone());
    for _ in 0..50 {
        if hub.is_connected(&id) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(hub.is_connected(&id));
    // A new code, a new pairing (new keys): the old connection is dropped.
    let id_copy = id.clone();
    let again = site
        .db
        .call(move |db| {
            bottleship::machines::new_pairing_code(db, &id_copy, bottleship::web::now())
        })
        .await
        .unwrap()
        .unwrap();
    pair(&site, &again).await.unwrap();
    assert!(!hub.is_connected(&id));
    let ended = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match old.next().await {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return true,
                _ => {}
            }
        }
    })
    .await;
    assert_eq!(ended, Ok(true));
}

#[tokio::test]
async fn one_address_holds_only_a_few_handshakes_and_each_ends_on_time() {
    let _turn = TURN.lock().await;
    let site = site().await;
    // Three silent connections from one address take its places…
    let mut silent = Vec::new();
    for _ in 0..bottleship::machines::PER_ADDRESS {
        silent.push(open(&site, "connect").await);
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    // …so a fourth is told to try later.
    let url = format!("ws://{}/ghostship/connect", site.address);
    assert!(tokio_tungstenite::connect_async(url.clone()).await.is_err());
    // The deadline ends them (Bottleship closes each), and the places come
    // back.
    for socket in &mut silent {
        let closed = tokio::time::timeout(Duration::from_secs(17), async {
            loop {
                match socket.next().await {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                    _ => {}
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "Bottleship closed the silent connection");
    }
    assert!(tokio_tungstenite::connect_async(url).await.is_ok());
}

/// Connects a paired pretend Ghostship and sends its Hello.
async fn connected(site: &Site, name: &str) -> (String, Socket, ghostship_proto::Channel) {
    connected_with(site, name, &["restart"], &[]).await
}

/// [`connected`], with its Hello saying what it allows and understands.
async fn connected_with(
    site: &Site,
    name: &str,
    allowed: &[&str],
    features: &[&str],
) -> (String, Socket, ghostship_proto::Channel) {
    let (id, code) = add_machine(site, name).await;
    let (keys, bottleship_key, _) = pair(site, &code).await.unwrap();
    let (started, first) = ghostship_proto::session_start(&id, &keys, &bottleship_key).unwrap();
    let mut socket = open(site, "connect").await;
    socket.send(Message::Binary(first.into())).await.unwrap();
    let Message::Binary(answer) = next(&mut socket).await else {
        panic!("no answer")
    };
    let mut channel = started.finish(&answer).unwrap();
    let hello = FromGhostship::Hello {
        version: "1".into(),
        hostname: name.into(),
        os: "L".into(),
        arch: "x".into(),
        allowed: allowed.iter().map(|word| (*word).to_string()).collect(),
        features: features.iter().map(|word| (*word).to_string()).collect(),
    };
    socket
        .send(Message::Binary(channel.seal(&hello).unwrap().into()))
        .await
        .unwrap();
    let hub = bottleship::machines::Hub::new(site.db.clone());
    for _ in 0..50 {
        if hub.is_connected(&id) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    (id, socket, channel)
}

#[tokio::test]
async fn an_unanswered_action_is_no_answer_and_only_its_machine_can_answer() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (a, mut a_socket, mut a_channel) = connected(&site, "A").await;
    let (_b, mut b_socket, mut b_channel) = connected(&site, "B").await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let asking = {
        let (hub, a) = (hub.clone(), a.clone());
        tokio::spawn(async move {
            hub.act(&a, ghostship_proto::ContainerAction::Stop, "jellyfin")
                .await
        })
    };
    let ToGhostship::Action(asked) = next_request(&mut a_socket, &mut a_channel).await else {
        panic!("expected an action")
    };
    // Machine B answers A's request: ignored.
    let forged = FromGhostship::Result {
        id: asked.id,
        ok: true,
        message: "stopped".into(),
    };
    b_socket
        .send(Message::Binary(b_channel.seal(&forged).unwrap().into()))
        .await
        .unwrap();
    // A says nothing: after the wait, it is "no answer", never "done".
    assert_eq!(
        asking.await.unwrap(),
        bottleship::machines::Answer::NoAnswer
    );
    // Not connected at all: said so at once.
    assert_eq!(
        hub.act("nobody", ghostship_proto::ContainerAction::Stop, "x")
            .await,
        bottleship::machines::Answer::NotConnected
    );
}

#[tokio::test]
async fn log_lines_come_back_for_the_one_asking_and_nothing_is_kept() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) = connected(&site, "Logs box").await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let asking = {
        let (hub, id) = (hub.clone(), id.clone());
        tokio::spawn(async move { hub.logs(&id, "sonarr", 0, 200).await })
    };
    let ToGhostship::Logs(asked) = next_request(&mut socket, &mut channel).await else {
        panic!("expected a logs request")
    };
    assert_eq!((asked.container.as_str(), asked.lines), ("sonarr", 200));
    let lines = vec![
        ghostship_proto::LogLine {
            at_ns: 10,
            error_stream: false,
            text: "<script>alert(1)</script> started".into(),
        },
        ghostship_proto::LogLine {
            at_ns: 11,
            error_stream: true,
            text: "ERROR \u{202e}disk full".into(),
        },
    ];
    let answer = FromGhostship::LogLines {
        id: asked.id,
        lines,
    };
    socket
        .send(Message::Binary(channel.seal(&answer).unwrap().into()))
        .await
        .unwrap();
    let got = asking.await.unwrap().unwrap();
    assert_eq!(got.len(), 2);
    // Invisible formatting characters are removed on Bottleship's side too.
    assert_eq!(got[1].text, "ERROR disk full");
    assert_eq!(
        bottleship::machines::words::log_level(&got[1].text, true),
        "error"
    );
    // Nothing about the lines was stored.
    let stored: i64 = site
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM machine_stats", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(stored, 0);
    // A refusal comes back as one.
    let asking = {
        let (hub, id) = (hub.clone(), id.clone());
        tokio::spawn(async move { hub.logs(&id, "db", 0, 50).await })
    };
    let ToGhostship::Logs(asked) = next_request(&mut socket, &mut channel).await else {
        panic!("expected a logs request")
    };
    let refused = FromGhostship::Result {
        id: asked.id,
        ok: false,
        message: "this machine doesn't allow \"logs\"".into(),
    };
    socket
        .send(Message::Binary(channel.seal(&refused).unwrap().into()))
        .await
        .unwrap();
    assert!(matches!(
        asking.await.unwrap(),
        Err(bottleship::machines::Answer::Refused(_))
    ));
}

#[tokio::test]
async fn a_ghostship_that_understands_is_asked_for_its_inventory_and_the_answer_is_kept() {
    use ghostship_proto::inventory::{ContainerDetail, InventoryPart, pages};
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) =
        connected_with(&site, "Inventory box", &["containers"], &["inventory"]).await;
    // Asked a few seconds after it connects.
    let ToGhostship::Inventory(asked) = next_request(&mut socket, &mut channel).await else {
        panic!("expected an inventory request")
    };
    let parts = vec![
        InventoryPart::Containers(vec![ContainerDetail {
            name: "jellyfin".into(),
            project: Some("media".into()),
            ..ContainerDetail::default()
        }]),
        InventoryPart::Images(Vec::new()),
        InventoryPart::Networks(Vec::new()),
        InventoryPart::Quadlets(Vec::new()),
    ];
    // Pages for an id it wasn't asked for are dropped.
    for page in pages(asked.id + 1000, 1, parts.clone(), false) {
        let message = FromGhostship::Inventory(page);
        socket
            .send(Message::Binary(channel.seal(&message).unwrap().into()))
            .await
            .unwrap();
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let read = |site: &Site| {
        let (db, id) = (site.db.clone(), id.clone());
        async move {
            db.read(move |db| bottleship::machines::inventory::get(db, &id))
                .await
                .unwrap()
        }
    };
    assert!(read(&site).await.is_none());
    for page in pages(asked.id, 1, parts, false) {
        let message = FromGhostship::Inventory(page);
        socket
            .send(Message::Binary(channel.seal(&message).unwrap().into()))
            .await
            .unwrap();
    }
    let mut kept = None;
    for _ in 0..50 {
        kept = read(&site).await;
        if kept.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let kept = kept.expect("the answer was kept");
    assert_eq!(kept.containers[0].name, "jellyfin");
    assert_eq!(kept.containers[0].project.as_deref(), Some("media"));
}

#[tokio::test]
async fn names_are_asked_for_once_and_only_from_a_ghostship_that_sends_them() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (_id, mut socket, mut channel) =
        connected_with(&site, "Names box", &["devices", "sweep"], &["names"]).await;
    let first = next_request(&mut socket, &mut channel).await;
    assert!(matches!(first, ToGhostship::NamesWanted(_)), "{first:?}");
    // Once per session: not again.
    let quiet = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let request = next_request(&mut socket, &mut channel).await;
            assert!(
                !matches!(request, ToGhostship::NamesWanted(_)),
                "asked twice"
            );
        }
    })
    .await;
    assert!(quiet.is_err());
    // An older Ghostship (no "names" in its Hello) is never sent it.
    let (_id, mut socket, mut channel) = connected_with(
        &site,
        "Old names box",
        &["devices", "sweep"],
        &["inventory"],
    )
    .await;
    let quiet = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let request = next_request(&mut socket, &mut channel).await;
            assert!(
                !matches!(request, ToGhostship::NamesWanted(_)),
                "an older Ghostship was sent NamesWanted"
            );
        }
    })
    .await;
    assert!(quiet.is_err());
}

#[tokio::test]
async fn an_older_ghostship_is_never_asked_for_its_inventory() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (_id, mut socket, mut channel) =
        connected_with(&site, "Old box", &["containers"], &[]).await;
    // Past the first ask (5 seconds in): only pings came.
    let quiet = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let request = next_request(&mut socket, &mut channel).await;
            assert!(
                !matches!(request, ToGhostship::Inventory(_)),
                "an older Ghostship was asked for its inventory"
            );
        }
    })
    .await;
    assert!(quiet.is_err());
}

#[tokio::test]
async fn units_are_asked_for_once_stored_and_only_with_a_ghostship_that_lists_them() {
    use ghostship_proto::units::{Unit, UnitAction};
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) =
        connected_with(&site, "Units box", &["units"], &["units"]).await;
    let first = next_request(&mut socket, &mut channel).await;
    assert!(matches!(first, ToGhostship::UnitsWanted(_)), "{first:?}");
    // A report after that is kept.
    let report = FromGhostship::Units {
        at: 1,
        units: vec![Unit {
            name: "jellyfin.service".into(),
            description: "Jellyfin".into(),
            load: "loaded".into(),
            active: "active".into(),
            sub: "running".into(),
            since: 100,
        }],
    };
    socket
        .send(Message::Binary(channel.seal(&report).unwrap().into()))
        .await
        .unwrap();
    let mut kept = Vec::new();
    for _ in 0..50 {
        let lookup = id.clone();
        kept = site
            .db
            .read(move |db| bottleship::machines::units::list(db, &lookup))
            .await
            .unwrap();
        if !kept.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].name, "jellyfin.service");
    // Not asked twice.
    let quiet = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let request = next_request(&mut socket, &mut channel).await;
            assert!(
                !matches!(request, ToGhostship::UnitsWanted(_)),
                "asked twice"
            );
        }
    })
    .await;
    assert!(quiet.is_err());

    // An older Ghostship is never sent UnitsWanted, nor a unit action.
    let (old_id, mut socket, mut channel) = connected_with(
        &site,
        "Old units box",
        &["units", "unit_control"],
        &["names"],
    )
    .await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let asking = tokio::spawn(async move {
        hub.unit_act(&old_id, UnitAction::Restart, "jellyfin.service")
            .await
    });
    let quiet = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let request = next_request(&mut socket, &mut channel).await;
            assert!(
                !matches!(
                    request,
                    ToGhostship::UnitsWanted(_) | ToGhostship::UnitAction(_)
                ),
                "an older Ghostship was sent a unit message: {request:?}"
            );
        }
    })
    .await;
    assert!(quiet.is_err());
    asking.abort();
}
