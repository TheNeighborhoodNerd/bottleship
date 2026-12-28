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
        traefik: bottleship::traefik::Traefik::for_tests(db.clone(), &auth),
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
        themes: None,
        pictures: Default::default(),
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
        seat: None,
        details: None,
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
        problem: None,
        containers: vec![Container {
            oom_killed: false,
            pod: None,
            protected: false,
            labels: Vec::new(),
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

/// #513: `bottleship machine-add`.
#[tokio::test]
async fn machine_add_prints_a_code_that_pairs() {
    // Pairing takes a handshake place, which the other pairing tests fill.
    let _turn = TURN.lock().await;
    let site = site().await;
    let code = site
        .db
        .call(|db| {
            bottleship::machines::add_from_server_shell(db, " Server ", bottleship::web::now())
        })
        .await
        .unwrap()
        .unwrap();
    let typed = PairingCode::parse(&code.shown()).unwrap();
    let (_, _, id) = pair(&site, &typed).await.unwrap();
    assert_eq!(machine(&site, &id).await.name, "Server");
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
        seat: None,
        details: None,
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
        seat: None,
        details: None,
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
        seat: None,
        details: None,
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
    // The live detector (what colours the Logs tab) reads it as an error.
    assert_eq!(
        ghostship_proto::alerts::level::from_text(&got[1].text),
        ghostship_proto::alerts::LogLevel::Error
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
        message: "this host doesn't allow \"logs\"".into(),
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

/// The next request that isn't a ping, or `None` within `wait`.
async fn request_within(
    socket: &mut Socket,
    channel: &mut ghostship_proto::Channel,
    wait: Duration,
) -> Option<ToGhostship> {
    tokio::time::timeout(wait, next_request(socket, channel))
        .await
        .ok()
}

#[tokio::test]
async fn an_older_ghostship_is_never_sent_the_new_requests() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) =
        connected_with(&site, "old", &["inspect", "containers"], &[]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    // Refused at once, without waiting for an answer.
    let asked = tokio::time::timeout(Duration::from_secs(5), hub.inspect(&id, "web")).await;
    assert!(matches!(
        asked,
        Ok(Err(bottleship::machines::Answer::Refused(_)))
    ));
    // Even sent straight to the connection, it is not passed on.
    assert!(hub.send(
        &id,
        ToGhostship::Inspect(ghostship_proto::inspect::InspectRequest {
            id: 5,
            at: 0,
            container: "web".into(),
        })
    ));
    let sent = request_within(&mut socket, &mut channel, Duration::from_secs(1)).await;
    assert!(!matches!(sent, Some(ToGhostship::Inspect(_))), "{sent:?}");
}

#[tokio::test]
async fn details_come_back_cleaned_and_an_unasked_answer_is_dropped() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) =
        connected_with(&site, "new", &["inspect", "containers"], &["inspect"]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());

    // An answer nobody asked for is dropped; the connection stays open.
    let stray = FromGhostship::Inspected {
        id: 999_999,
        details: Box::default(),
    };
    socket
        .send(Message::Binary(channel.seal(&stray).unwrap().into()))
        .await
        .unwrap();

    let asking = {
        let (hub, id) = (hub.clone(), id.clone());
        tokio::spawn(async move { hub.inspect(&id, "web").await })
    };
    let Some(ToGhostship::Inspect(asked)) =
        request_within(&mut socket, &mut channel, Duration::from_secs(5)).await
    else {
        panic!("expected an inspect request")
    };
    assert_eq!(asked.container, "web");
    // A careless Ghostship shows a secret; Bottleship hides it again.
    let details = ghostship_proto::inspect::ContainerDetails {
        name: "web".into(),
        env: vec![ghostship_proto::inspect::EnvVar {
            name: "TOKEN".into(),
            value: Some("abc".into()),
        }],
        ..Default::default()
    };
    let answer = FromGhostship::Inspected {
        id: asked.id,
        details: Box::new(details),
    };
    socket
        .send(Message::Binary(channel.seal(&answer).unwrap().into()))
        .await
        .unwrap();
    let got = asking.await.unwrap().unwrap();
    assert_eq!(got.name, "web");
    assert_eq!(got.env[0].value, None);
    assert!(hub.is_connected(&id));
}

#[tokio::test]
async fn storage_pages_are_put_together_in_order() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) =
        connected_with(&site, "disks", &["containers"], &["storage"]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let asking = {
        let (hub, id) = (hub.clone(), id.clone());
        tokio::spawn(async move { hub.storage(&id).await })
    };
    let Some(ToGhostship::Storage(asked)) =
        request_within(&mut socket, &mut channel, Duration::from_secs(5)).await
    else {
        panic!("expected a storage request")
    };
    let image = |name: &str| ghostship_proto::storage::ImageUse {
        id: name.into(),
        tags: vec![format!("example.com/{name}:1")],
        size: 10,
        shared_size: None,
        created: 0,
        containers: 0,
        kept: None,
    };
    for (page, name) in [(1, "second"), (0, "first")] {
        let part = FromGhostship::Storage(ghostship_proto::storage::StoragePage {
            id: asked.id,
            at: 7,
            page,
            pages: 2,
            truncated: false,
            part: ghostship_proto::storage::StoragePart::Images(vec![image(name)]),
        });
        socket
            .send(Message::Binary(channel.seal(&part).unwrap().into()))
            .await
            .unwrap();
    }
    let storage = asking.await.unwrap().unwrap();
    let names: Vec<&str> = storage
        .images
        .iter()
        .map(|image| image.id.as_str())
        .collect();
    assert_eq!(names, ["first", "second"]);
    // Asked again within the minute: kept, not asked again.
    let again = tokio::time::timeout(Duration::from_secs(2), hub.storage(&id)).await;
    assert!(matches!(again, Ok(Ok(_))));
}

/// Every request sent within `wait`, Pings aside.
async fn requests_within(
    socket: &mut Socket,
    channel: &mut ghostship_proto::Channel,
    wait: Duration,
) -> Vec<ToGhostship> {
    let mut seen = Vec::new();
    while let Some(request) = request_within(socket, channel, wait).await {
        seen.push(request);
    }
    seen
}

#[tokio::test]
async fn update_report_is_asked_once_and_stored() {
    use ghostship_proto::updates::{UpdateItem, UpdateReport, UpdateSource, UpdateState};
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) = connected_with(
        &site,
        "updates",
        &["update", "registries"],
        &["update_check", "registries"],
    )
    .await;
    let sent = requests_within(&mut socket, &mut channel, Duration::from_secs(2)).await;
    let count =
        |wanted: fn(&ToGhostship) -> bool| sent.iter().filter(|request| wanted(request)).count();
    assert_eq!(
        count(|r| matches!(r, ToGhostship::UpdatesWanted(_))),
        1,
        "{sent:?}"
    );
    assert_eq!(
        count(|r| matches!(r, ToGhostship::RegistriesWanted(_))),
        1,
        "{sent:?}"
    );
    let report = FromGhostship::UpdateReport(UpdateReport {
        at: 50,
        checked_at: 50,
        items: vec![UpdateItem {
            change: None,
            container: "paperless".into(),
            image: "ghcr.io/example/paperless:2".into(),
            state: UpdateState::Newer,
            source: UpdateSource::Registry,
            can_update: true,
            why_not: None,
            quadlet: false,
            volumes: vec!["paperless_data".into()],
            version: Some("0123456789abcdef".into()),
        }],
        podman_error: None,
    });
    socket
        .send(Message::Binary(channel.seal(&report).unwrap().into()))
        .await
        .unwrap();
    let mut rows = Vec::new();
    for _ in 0..50 {
        rows = site
            .db
            .read(bottleship::machines::updates::all)
            .await
            .unwrap();
        if !rows.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].machine_id, id);
    assert_eq!(rows[0].volumes, ["paperless_data"]);
}

#[tokio::test]
async fn an_older_ghostship_is_never_sent_updates_wanted() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (_id, mut socket, mut channel) =
        connected_with(&site, "older", &["update", "registries"], &[]).await;
    let sent = requests_within(&mut socket, &mut channel, Duration::from_secs(2)).await;
    assert!(
        !sent.iter().any(|request| matches!(
            request,
            ToGhostship::UpdatesWanted(_) | ToGhostship::RegistriesWanted(_)
        )),
        "{sent:?}"
    );
}

/// Every file under `folder`, read whole.
fn all_bytes(folder: &std::path::Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            bytes.extend(all_bytes(&path));
        } else if let Ok(read) = std::fs::read(&path) {
            bytes.extend(read);
        }
    }
    bytes
}

#[tokio::test]
async fn password_never_stored() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) =
        connected_with(&site, "registry", &["registries"], &["registries"]).await;
    // Made of parts so no scanner takes it for a real secret.
    let secret = ["sea", "-lion-", "7731"].concat();
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let asking = {
        let (hub, id, secret) = (hub.clone(), id.clone(), secret.clone());
        tokio::spawn(async move {
            hub.registry_login(&id, None, "ghcr.io".into(), "robot".into(), secret)
                .await
        })
    };
    let asked = loop {
        match request_within(&mut socket, &mut channel, Duration::from_secs(5)).await {
            Some(ToGhostship::RegistryLogin(asked)) => break asked,
            Some(_) => {}
            None => panic!("no login request came"),
        }
    };
    assert_eq!(asked.password, secret);
    assert!(!format!("{asked:?}").contains(&secret));
    let answer = FromGhostship::Result {
        id: asked.id,
        ok: true,
        message: "login saved for ghcr.io".into(),
    };
    socket
        .send(Message::Binary(channel.seal(&answer).unwrap().into()))
        .await
        .unwrap();
    let came = asking.await.unwrap();
    assert!(
        matches!(came, bottleship::machines::Answer::Done(_)),
        "{came:?}"
    );
    let stored = all_bytes(site._folder.path());
    assert!(
        !stored
            .windows(secret.len())
            .any(|window| window == secret.as_bytes()),
        "the password is in Bottleship's files"
    );
}

#[tokio::test]
async fn an_update_in_a_run_waits_for_its_outcome() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) = connected_with(&site, "bulk", &["update"], &[]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let waiting = {
        let (hub, id) = (hub.clone(), id.clone());
        tokio::spawn(async move {
            hub.act_and_wait(&id, ghostship_proto::ContainerAction::Update, "web")
                .await
        })
    };
    let asked = loop {
        match request_within(&mut socket, &mut channel, Duration::from_secs(5)).await {
            Some(ToGhostship::Action(asked)) => break asked,
            Some(_) => {}
            None => panic!("no action came"),
        }
    };
    assert_eq!(asked.container, "web");
    let started = FromGhostship::Result {
        id: asked.id,
        ok: true,
        message: "updating web".into(),
    };
    socket
        .send(Message::Binary(channel.seal(&started).unwrap().into()))
        .await
        .unwrap();
    // Started is not finished: the run still waits.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!waiting.is_finished());
    let ended = FromGhostship::Updated {
        container: "web".into(),
        outcome: ghostship_proto::UpdateOutcome::PutBack,
        message: "the new version didn't start; the old one is back".into(),
        keeps_mark: false,
        // As an older Ghostship says it.
        request: None,
    };
    socket
        .send(Message::Binary(channel.seal(&ended).unwrap().into()))
        .await
        .unwrap();
    let came = tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        came,
        bottleship::machines::Answer::Refused(
            "the new version didn't start; the old one is back".into()
        )
    );
}

#[tokio::test]
async fn log_search_pages_are_put_together_in_order_and_cleaned() {
    use ghostship_proto::LogLine;
    use ghostship_proto::logs::LogsPage;
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) =
        connected_with(&site, "logs", &["containers", "logs"], &["log_search"]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let asking = {
        let (hub, id) = (hub.clone(), id.clone());
        tokio::spawn(async move {
            hub.logs_range(
                &id,
                bottleship::machines::asks::LogsAsk {
                    container: "jellyfin".into(),
                    since_ns: 1_000,
                    until_ns: 9_000,
                    contains: "disk".into(),
                    most: 200,
                    regex: false,
                    bars: 0,
                    invert: false,
                    stream: 0,
                },
            )
            .await
        })
    };
    let Some(ToGhostship::LogsRange(asked)) =
        request_within(&mut socket, &mut channel, Duration::from_secs(5)).await
    else {
        panic!("expected a log search request")
    };
    assert_eq!(
        (
            asked.container.as_str(),
            asked.contains.as_str(),
            asked.since_ns,
            asked.most
        ),
        ("jellyfin", "disk", 1_000, 200)
    );
    let secret = ["k3y", "-of-", "9921"].concat();
    let line = |at_ns: i64, text: String| LogLine {
        at_ns,
        error_stream: false,
        text,
    };
    // The last page first: Bottleship waits for all and keeps their order.
    let pages = [
        LogsPage {
            id: asked.id,
            page: 1,
            last: true,
            scanned: 40,
            cut: true,
            oldest_ns: Some(1_500),
            lines: vec![line(
                3_000,
                format!("GET /cover?api_key={secret} disk full"),
            )],
            counts: None,
        },
        LogsPage {
            id: asked.id,
            page: 0,
            last: false,
            scanned: 20,
            cut: false,
            oldest_ns: None,
            lines: vec![line(2_000, "disk check started".into())],
            counts: None,
        },
    ];
    for page in pages {
        socket
            .send(Message::Binary(
                channel.seal(&FromGhostship::LogsPage(page)).unwrap().into(),
            ))
            .await
            .unwrap();
    }
    let found = asking.await.unwrap().unwrap();
    let texts: Vec<&str> = found.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(texts.len(), 2);
    assert_eq!(texts[0], "disk check started");
    assert!(texts[1].contains("disk full"));
    assert!(!texts[1].contains(&secret), "{texts:?}");
    assert!(found.cut);
    assert_eq!(found.oldest_ns, Some(1_500));
}

// ------------------------------------------------------------ C3 stacks

fn quadlet_place(name: &str) -> ghostship_proto::stacks::StackPlace {
    ghostship_proto::stacks::StackPlace {
        kind: ghostship_proto::stacks::StackKind::Quadlet,
        role: ghostship_proto::stacks::FolderRole::Stacks,
        folder: 0,
        name: name.into(),
    }
}

fn stack_summary(name: &str) -> ghostship_proto::stacks::StackSummary {
    ghostship_proto::stacks::StackSummary {
        place: quadlet_place(name),
        writable: true,
        protected: false,
        previous: false,
        files: vec![ghostship_proto::stacks::StackFileInfo {
            name: "web.container".into(),
            kind: "container".into(),
            hmac: "cd".repeat(32),
            bytes: 30,
        }],
        units: Vec::new(),
        containers: Vec::new(),
        warnings: Vec::new(),
    }
}

async fn send(
    socket: &mut Socket,
    channel: &mut ghostship_proto::Channel,
    message: &FromGhostship,
) {
    socket
        .send(Message::Binary(channel.seal(message).unwrap().into()))
        .await
        .unwrap();
}

#[tokio::test]
async fn stacks_are_asked_only_from_a_ghostship_that_lists_them() {
    let _turn = TURN.lock().await;
    let site = site().await;
    // An older Ghostship: never asked, and a write is refused unsent.
    let (old, mut old_socket, mut old_channel) =
        connected_with(&site, "old stacks", &["containers", "stack_write"], &[]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let write = bottleship::machines::asks::StackWrite {
        place: quadlet_place("media"),
        files: Vec::new(),
        remove: Vec::new(),
        expect: Vec::new(),
        deploy: false,
        put_back_on_failure: false,
    };
    let refused =
        tokio::time::timeout(Duration::from_secs(5), hub.stack_write(&old, write, None)).await;
    assert!(matches!(
        refused,
        Ok(Err(bottleship::machines::Answer::Refused(_)))
    ));
    let sent = requests_within(&mut old_socket, &mut old_channel, Duration::from_secs(6)).await;
    assert!(
        !sent.iter().any(|request| matches!(
            request,
            ToGhostship::StacksAsk(_) | ToGhostship::StackWrite(_)
        )),
        "{sent:?}"
    );

    // One that lists them is asked with the inventory; the answer is kept.
    let (id, mut socket, mut channel) =
        connected_with(&site, "new stacks", &["containers"], &["stacks"]).await;
    let asked = loop {
        match request_within(&mut socket, &mut channel, Duration::from_secs(10)).await {
            Some(ToGhostship::StacksAsk(asked)) => break asked,
            Some(_) => {}
            None => panic!("no stacks request came"),
        }
    };
    let page = FromGhostship::Stacks(ghostship_proto::stacks::StacksPage {
        id: asked.id,
        at: 1,
        page: 0,
        pages: 1,
        truncated: false,
        engine: ghostship_proto::stacks::Engine::Podman,
        selinux: Some(false),
        stacks: vec![stack_summary("media")],
        bind_roots: Vec::new(),
    });
    send(&mut socket, &mut channel, &page).await;
    let mut kept = None;
    for _ in 0..50 {
        kept = hub.stacks(&id).await.ok();
        if kept.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let kept = kept.expect("the stacks were kept");
    assert_eq!(kept.stacks[0].place.name, "media");
}

#[tokio::test]
async fn stack_files_go_to_the_asker_and_are_never_stored() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) =
        connected_with(&site, "files", &["containers", "stack_read"], &["stacks"]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let asking = {
        let (hub, id) = (hub.clone(), id.clone());
        tokio::spawn(async move { hub.stack_files(&id, &quadlet_place("media")).await })
    };
    let asked = loop {
        match request_within(&mut socket, &mut channel, Duration::from_secs(5)).await {
            Some(ToGhostship::StackRead(asked)) => break asked,
            Some(_) => {}
            None => panic!("no read request came"),
        }
    };
    // Invented text, made of parts so it is easy to look for.
    let text = ["[Container]\nImage=example.com/", "pelican-", "4410", "\n"].concat();
    for page in ghostship_proto::stacks::files_pages(
        asked.id,
        vec![ghostship_proto::stacks::StackFile {
            name: "web.container".into(),
            text: text.clone(),
        }],
    ) {
        send(&mut socket, &mut channel, &FromGhostship::StackFiles(page)).await;
    }
    let files = asking.await.unwrap().unwrap();
    assert_eq!(files[0].text, text);
    let marker = ["pelican-", "4410"].concat();
    let stored = all_bytes(site._folder.path());
    assert!(
        !stored
            .windows(marker.len())
            .any(|window| window == marker.as_bytes()),
        "a stack's text is in Bottleship's files"
    );
}

#[tokio::test]
async fn written_files_are_marked_known_for_host_watch() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) = connected_with(
        &site,
        "writes",
        &["containers", "stack_write"],
        &["stacks", "stack_files"],
    )
    .await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let asking = {
        let (hub, id) = (hub.clone(), id.clone());
        tokio::spawn(async move {
            hub.stack_act(
                &id,
                &quadlet_place("media"),
                ghostship_proto::stacks::StackAction::Deploy,
                Vec::new(),
                None,
            )
            .await
        })
    };
    let asked = loop {
        match request_within(&mut socket, &mut channel, Duration::from_secs(5)).await {
            Some(ToGhostship::StackAct(asked)) => break asked,
            Some(_) => {}
            None => panic!("no stack request came"),
        }
    };
    let done = FromGhostship::StackDone(ghostship_proto::stacks::StackDone {
        id: asked.id,
        ok: true,
        message: "Deployed media.".into(),
        watched: vec![
            ghostship_proto::hostwatch::WatchedFile {
                path: "quadlets/4/media/web.container".into(),
                hmac: "ab".repeat(32),
            },
            ghostship_proto::hostwatch::WatchedFile {
                path: "quadlets/4/media/db.container".into(),
                hmac: "ef".repeat(32),
            },
        ],
        summary: Some(stack_summary("media")),
        output: vec!["Started web.service".into()],
    });
    send(&mut socket, &mut channel, &done).await;
    let answer = asking.await.unwrap().unwrap();
    assert!(answer.ok);
    let known: i64 = {
        let id = id.clone();
        site.db
            .read(move |db| {
                db.query_row(
                    "SELECT count(*) FROM host_watch_known WHERE machine_id = ?1 AND kind = 'file'",
                    [&id],
                    |row| row.get(0),
                )
            })
            .await
            .unwrap()
    };
    assert_eq!(known, 2);
}

/// A live answer with the speeds counted (`ready`) or not.
fn live_answer(id: u64, ready: bool, second: i64) -> FromGhostship {
    live_answer_with(id, ready, second, None)
}

/// The same, with a container round (read at that millisecond, every so many
/// seconds) holding one container.
fn live_answer_with(id: u64, ready: bool, second: i64, round: Option<(i64, u32)>) -> FromGhostship {
    FromGhostship::HostLive {
        id,
        live: ghostship_proto::host_live::HostLive {
            at_ms: second * 1000,
            ready,
            stats: ghostship_proto::Stats {
                cpu_percent: 20.0,
                memory_used: 1,
                memory_total: 2,
                container_usage: round
                    .map(|_| {
                        vec![ghostship_proto::ContainerUsage {
                            name: "web".into(),
                            cpu_percent: 12.5,
                            memory_used: 4096,
                            memory_limit: 0,
                            receive: 10,
                            send: 20,
                            network_missing: false,
                            disk_read: None,
                            disk_write: None,
                        }]
                    })
                    .unwrap_or_default(),
                ..Default::default()
            },
            containers_every: round.map_or(0, |(_, every)| every),
            containers_at_ms: round.map_or(0, |(at, _)| at),
        },
    }
}

async fn send_to(
    socket: &mut Socket,
    channel: &mut ghostship_proto::Channel,
    what: &FromGhostship,
) {
    socket
        .send(Message::Binary(channel.seal(what).unwrap().into()))
        .await
        .unwrap();
}

/// How many readings the database holds (the live view must add none).
async fn stored_readings(site: &Site) -> i64 {
    site.db
        .call(|db| db.query_row("SELECT count(*) FROM machine_stats", [], |row| row.get(0)))
        .await
        .unwrap()
}

#[tokio::test]
async fn an_older_ghostship_is_never_asked_for_the_one_minute_view() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) = connected_with(&site, "old", &["stats"], &[]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let asked = tokio::time::timeout(Duration::from_secs(5), hub.host_live(&id)).await;
    assert!(matches!(
        asked,
        Ok(Err(bottleship::machines::Answer::Refused(_)))
    ));
    let sent = request_within(&mut socket, &mut channel, Duration::from_secs(1)).await;
    assert!(!matches!(sent, Some(ToGhostship::HostLive(_))), "{sent:?}");
}

#[tokio::test]
async fn two_viewers_share_one_ask_and_nothing_is_stored() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) =
        connected_with(&site, "live", &["stats"], &["host_live"]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let before = stored_readings(&site).await;
    let viewers: Vec<_> = (0..2)
        .map(|_| {
            let (hub, id) = (hub.clone(), id.clone());
            tokio::spawn(async move { hub.host_live(&id).await })
        })
        .collect();
    let Some(ToGhostship::HostLive(asked)) =
        request_within(&mut socket, &mut channel, Duration::from_secs(5)).await
    else {
        panic!("expected a live request")
    };
    // The first answer has no speeds yet: nothing to draw, not zeros.
    send_to(
        &mut socket,
        &mut channel,
        &live_answer(asked.id, false, 1000),
    )
    .await;
    for viewer in viewers {
        assert_eq!(viewer.await.unwrap().unwrap().len(), 0);
    }
    // Two viewers, one ask: nothing else was sent.
    let second = request_within(&mut socket, &mut channel, Duration::from_millis(500)).await;
    assert!(
        !matches!(second, Some(ToGhostship::HostLive(_))),
        "{second:?}"
    );
    // A second later it asks again, and this time the reading is kept in memory.
    tokio::time::sleep(Duration::from_millis(900)).await;
    let asking = {
        let (hub, id) = (hub.clone(), id.clone());
        tokio::spawn(async move { hub.host_live(&id).await })
    };
    let Some(ToGhostship::HostLive(asked)) =
        request_within(&mut socket, &mut channel, Duration::from_secs(5)).await
    else {
        panic!("expected a second live request")
    };
    send_to(
        &mut socket,
        &mut channel,
        &live_answer(asked.id, true, 1001),
    )
    .await;
    let samples = asking.await.unwrap().unwrap();
    assert_eq!(samples.len(), 1);
    assert_eq!(samples[0].at, 1001);
    assert_eq!(samples[0].cpu, 20.0);
    // The stored readings are what they were.
    assert_eq!(stored_readings(&site).await, before);
}

#[tokio::test]
async fn a_failed_ask_is_not_repeated_at_once() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) =
        connected_with(&site, "quiet", &["stats"], &["host_live"]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let asking = {
        let (hub, id) = (hub.clone(), id.clone());
        tokio::spawn(async move { hub.host_live(&id).await })
    };
    // Asked, and never answered.
    let Some(ToGhostship::HostLive(_)) =
        request_within(&mut socket, &mut channel, Duration::from_secs(5)).await
    else {
        panic!("expected a live request")
    };
    assert!(asking.await.unwrap().is_err());
    // Straight after, the failure is given again without asking.
    assert!(hub.host_live(&id).await.is_err());
    let again = request_within(&mut socket, &mut channel, Duration::from_millis(500)).await;
    assert!(
        !matches!(again, Some(ToGhostship::HostLive(_))),
        "{again:?}"
    );
}

/// Asks the live view once and answers with `answer`; the samples after it.
async fn one_live_ask(
    hub: &bottleship::machines::Hub,
    id: &str,
    socket: &mut Socket,
    channel: &mut ghostship_proto::Channel,
    answer: impl Fn(u64) -> FromGhostship,
) -> Vec<bottleship::machines::Reading> {
    let asking = {
        let (hub, id) = (hub.clone(), id.to_string());
        tokio::spawn(async move { hub.host_live(&id).await })
    };
    let Some(ToGhostship::HostLive(asked)) =
        request_within(socket, channel, Duration::from_secs(5)).await
    else {
        panic!("expected a live request")
    };
    send_to(socket, channel, &answer(asked.id)).await;
    asking.await.unwrap().unwrap()
}

#[tokio::test]
async fn container_rounds_come_in_the_stream_once_each_and_only_where_allowed() {
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) =
        connected_with(&site, "boxes", &["stats", "containers"], &["host_live"]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let before = stored_readings(&site).await;
    // No answer yet: nobody has said how often.
    assert_eq!(hub.host_live_containers_every(&id), 0);
    one_live_ask(&hub, &id, &mut socket, &mut channel, |ask| {
        live_answer(ask, false, 2000)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    let samples = one_live_ask(&hub, &id, &mut socket, &mut channel, |ask| {
        live_answer_with(ask, true, 2001, Some((2_001_000, 2)))
    })
    .await;
    assert_eq!(samples.len(), 1);
    assert_eq!(samples[0].container_usage.len(), 1);
    assert_eq!(samples[0].container_usage[0].name, "web");
    assert_eq!(hub.host_live_containers_every(&id), 2);
    // The next second brings the same round again: its point is not repeated.
    tokio::time::sleep(Duration::from_millis(900)).await;
    let samples = one_live_ask(&hub, &id, &mut socket, &mut channel, |ask| {
        live_answer_with(ask, true, 2002, Some((2_001_000, 2)))
    })
    .await;
    assert_eq!(samples.len(), 2);
    assert_eq!(samples[0].container_usage.len(), 1);
    assert!(samples[1].container_usage.is_empty());
    // Two seconds on, a new round: a new point.
    tokio::time::sleep(Duration::from_millis(900)).await;
    let samples = one_live_ask(&hub, &id, &mut socket, &mut channel, |ask| {
        live_answer_with(ask, true, 2003, Some((2_003_000, 2)))
    })
    .await;
    assert_eq!(samples.len(), 3);
    assert_eq!(samples[2].container_usage.len(), 1);
    // Nothing of it is stored.
    assert_eq!(stored_readings(&site).await, before);

    // A host that doesn't allow containers: the figures are dropped here too.
    let (other, mut socket, mut channel) =
        connected_with(&site, "closed", &["stats"], &["host_live"]).await;
    one_live_ask(&hub, &other, &mut socket, &mut channel, |ask| {
        live_answer(ask, false, 3000)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    let samples = one_live_ask(&hub, &other, &mut socket, &mut channel, |ask| {
        live_answer_with(ask, true, 3001, Some((3_001_000, 1)))
    })
    .await;
    assert_eq!(samples.len(), 1);
    assert!(samples[0].container_usage.is_empty());
    assert_eq!(hub.host_live_containers_every(&other), 0);
}

/// Ghostship's file names every passkey the host holds, whoever's it is, and
/// none are taken as "none held" before the host has said them (#624).
#[tokio::test]
async fn a_hosts_passkeys_are_known_only_once_it_has_said_them() {
    use bottleship::machines::host_file::held_keys;
    let _turn = TURN.lock().await;
    let site = site().await;
    let (id, mut socket, mut channel) =
        connected_with(&site, "Keys box", &["stats"], &["passkey"]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    assert_eq!(held_keys(hub.passkeys(&id).as_ref()), None);
    assert_eq!(hub.code_ready(&id), None);
    let line = |last: char| format!("pk1:example.com:ed25519:{}{last}", "A".repeat(42));
    let said = |keys: Vec<String>| FromGhostship::Allowed {
        allowed: vec!["stats".into()],
        unlocked_until: None,
        passkeys: keys.clone(),
        passkey_once: Some("once".into()),
        code_ready: Some(keys.is_empty()),
        by_code: None,
    };
    let both = [line('A'), line('E')];
    // One Bottleship can't read: it can't say it has them all.
    for (keys, expected) in [
        (both.to_vec(), Some(both.join(","))),
        (vec![line('A'), "pk2:new".into()], None),
        (Vec::new(), Some(String::new())),
    ] {
        socket
            .send(Message::Binary(channel.seal(&said(keys)).unwrap().into()))
            .await
            .unwrap();
        let mut held = Some("never".to_string());
        for _ in 0..50 {
            held = held_keys(hub.passkeys(&id).as_ref());
            if held == expected {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(held, expected);
    }
    // The last one also said its own code is set up (#622).
    assert_eq!(hub.code_ready(&id), Some(true));
}

/// Answers for a host that has one known file, until its copy is ended: what
/// was asked, in order. `page`: what it sends for the file.
async fn host_with_a_file(
    mut socket: Socket,
    mut channel: ghostship_proto::Channel,
    page: &'static [u8],
) -> Vec<ghostship_proto::import_files::Act> {
    use ghostship_proto::import_files::{Act, Done};
    let mut asked = Vec::new();
    loop {
        let ToGhostship::ImportFiles(request) = next_request(&mut socket, &mut channel).await
        else {
            continue;
        };
        let done = match &request.act {
            Act::Copy { .. } => Done::Copied {
                copy: "c".repeat(32),
                size: 13,
                log: None,
            },
            Act::Page { .. } => Done::Page {
                data: ghostship_proto::terminal::encode(page),
                last: true,
            },
            _ => Done::Ended,
        };
        let answer = FromGhostship::ImportFiles {
            id: request.id,
            done,
        };
        send(&mut socket, &mut channel, &answer).await;
        let ended = matches!(request.act, Act::End { .. });
        asked.push(request.act);
        if ended {
            return asked;
        }
    }
}

#[tokio::test]
async fn a_known_file_is_asked_for_by_number_and_its_copy_always_ended() {
    use bottleship::imports::{from_host::Problem, from_known::fetch};
    use ghostship_proto::import_files::{Act, FEATURE, List, WORD};
    use std::os::unix::fs::PermissionsExt;
    let _turn = TURN.lock().await;
    let site = site().await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let number = "a".repeat(32);
    let path = "media/compose.yaml";
    for (name, page, whole, stays) in [
        ("whole", &b"services: {}\n"[..], true, true),
        ("short", &b"serv"[..], false, true),
        ("left", &b"services: {}\n"[..], false, false),
    ] {
        let (id, socket, channel) = connected_with(&site, name, &[WORD], &[FEATURE]).await;
        let host = tokio::spawn(host_with_a_file(socket, channel, page));
        let left = async {
            if stays {
                std::future::pending::<()>().await;
            }
        };
        let folder = site.db.data_dir();
        let got = fetch(&hub, folder, &id, List::Stacks, &number, path, left).await;
        let asked = host.await.unwrap();
        assert_eq!(
            asked[0],
            Act::Copy {
                number: number.clone()
            }
        );
        assert!(matches!(asked.last(), Some(Act::End { .. })), "{asked:?}");
        if whole {
            let copied = got.ok().unwrap();
            let file = copied.path();
            assert_eq!(std::fs::read(&file).unwrap(), page);
            let mode =
                |path: &std::path::Path| path.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&file), 0o600);
            assert_eq!(mode(file.parent().unwrap()), 0o700);
            // Deleted with it.
            drop(copied);
            assert!(!file.parent().unwrap().exists());
        } else if stays {
            assert!(matches!(got.err(), Some(Problem::Odd)));
        } else {
            // Nobody waited any more: not a page of it was read.
            assert!(matches!(got.err(), Some(Problem::Left)));
            assert_eq!(asked.len(), 2);
        }
    }
}

#[tokio::test]
async fn an_older_ghostship_is_never_asked_for_known_files() {
    use ghostship_proto::import_files::{List, WORD};
    let _turn = TURN.lock().await;
    let site = site().await;
    // With the word, but not the feature: then nothing is sent.
    let (id, mut socket, mut channel) = connected_with(&site, "old", &[WORD], &[]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    let number = "a".repeat(32);
    assert!(matches!(
        hub.import_file_copy(&id, &number).await,
        Err(bottleship::machines::Answer::Refused(_))
    ));
    let asking = tokio::spawn(async move { hub.import_files_look(&id, List::Stacks).await });
    let sent = request_within(&mut socket, &mut channel, Duration::from_secs(1)).await;
    assert!(
        !matches!(sent, Some(ToGhostship::ImportFiles(_))),
        "{sent:?}"
    );
    asking.abort();
}

/// "Update Ghostship" from the press to the host's report: the next host is
/// asked only once the one before it is back, a report sent twice counts
/// once, and a host that says no is not asked again.
#[tokio::test]
async fn ghostships_are_updated_one_after_the_other_and_a_report_counts_once() {
    use bottleship::machines::own_update::{self, End, State};
    use bottleship::machines::own_update_run::{Offer, carry_on};
    use ghostship_proto::self_update::{Blocked, Ended, Outcome, Status};
    let _turn = TURN.lock().await;
    let site = site().await;
    let allowed = &["stats", "update_ghostship"];
    let (a, mut a_socket, mut a_channel) =
        connected_with(&site, "A", allowed, &["self_update"]).await;
    let (b, mut b_socket, mut b_channel) =
        connected_with(&site, "B", allowed, &["self_update"]).await;
    let hub = bottleship::machines::Hub::new(site.db.clone());
    for (id, socket, channel) in [
        (&a, &mut a_socket, &mut a_channel),
        (&b, &mut b_socket, &mut b_channel),
    ] {
        let asked = next_request(socket, channel).await;
        assert!(matches!(asked, ToGhostship::SelfUpdateAsk(_)), "{asked:?}");
        let found = machine(&site, id).await;
        assert_eq!(hub.own_update_offer(&found), Offer::Unknown);
        let status = FromGhostship::SelfUpdateStatus(Status::default());
        send(socket, channel, &status).await;
        for _ in 0..50 {
            if hub.own_update_offer(&found) != Offer::Unknown {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(
            hub.own_update_offer(&found),
            Offer::Ready(Status::default())
        );
    }

    let hosts = [
        (a.clone(), Status::default()),
        (b.clone(), Status::default()),
    ];
    site.db
        .call(move |db| {
            db.execute(
                "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at)
                 VALUES (77, 'Sam', 'sam', 'x', 'admin', 1)",
                [],
            )?;
            own_update::begin(db, "run", &hosts, Some(77), bottleship::web::now())
        })
        .await
        .unwrap();
    let states = || async {
        site.db
            .read(|db| own_update::of_run(db, "run"))
            .await
            .unwrap()
            .into_iter()
            .map(|one| one.state)
            .collect::<Vec<_>>()
    };
    tokio::spawn(carry_on(site.db.clone(), "run".to_string()));
    let ToGhostship::SelfUpdate(asked) = next_request(&mut a_socket, &mut a_channel).await else {
        panic!("A was not asked")
    };
    assert_eq!(asked.version, bottleship::VERSION);
    assert_eq!(states().await, [State::Going, State::Waiting]);
    let started = FromGhostship::SelfUpdateAnswer {
        id: asked.id,
        refused: None,
    };
    send(&mut a_socket, &mut a_channel, &started).await;

    // B can't report for A's run; A's own report, sent twice, is kept once.
    let done = FromGhostship::SelfUpdateDone(Outcome {
        run: asked.run,
        started: 1,
        ended: 2,
        from: "1".into(),
        to: Some("2".into()),
        result: Ended::Updated,
    });
    send(&mut b_socket, &mut b_channel, &done).await;
    let kept = next_request(&mut b_socket, &mut b_channel).await;
    assert!(matches!(kept, ToGhostship::SelfUpdateKept(_)), "{kept:?}");
    assert_eq!(states().await, [State::Going, State::Waiting]);
    send(&mut a_socket, &mut a_channel, &done).await;
    send(&mut a_socket, &mut a_channel, &done).await;
    let ToGhostship::SelfUpdateKept(kept) = next_request(&mut a_socket, &mut a_channel).await
    else {
        panic!("A may not forget its report yet")
    };
    assert_eq!(kept.run, asked.run);

    // Only now is it B's turn, and B says no.
    let ToGhostship::SelfUpdate(asked) = next_request(&mut b_socket, &mut b_channel).await else {
        panic!("B was not asked")
    };
    let refused = FromGhostship::SelfUpdateAnswer {
        id: asked.id,
        refused: Some(Blocked::Busy),
    };
    send(&mut b_socket, &mut b_channel, &refused).await;
    let expected = [
        State::Ended(End::Host(Ended::Updated)),
        State::Ended(End::Refused(Blocked::Busy)),
    ];
    for _ in 0..50 {
        if states().await == expected {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(states().await, expected);
}
