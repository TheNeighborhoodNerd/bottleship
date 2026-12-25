//! Capabilities and app connections (step 29, s50): https with one confirmed
//! certificate, tiles moved onto connections, the capability check, events.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

use std::sync::Arc;
use std::time::Duration;

use bottleship::auth::{Auth, SecretKey};
use bottleship::capabilities::{Capability, Grant, Holder};
use bottleship::config::Config;
use bottleship::connections::Connections;
use bottleship::events::{EventKind, Events};
use bottleship::fetch::{AppAddress, FetchError, Request};
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use sha2::Digest;
use tempfile::TempDir;

fn now() -> i64 {
    bottleship::web::now()
}

async fn database() -> (bottleship::db::Db, Auth, TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let config = Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    (db, auth, folder)
}

/// A pretend https app on localhost with its own certificate, answering
/// every request with a small JSON. Returns its address and the
/// certificate's SHA-256.
async fn https_app(which: &str) -> (String, Vec<u8>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    let cert = CertificateDer::from_pem_file(format!("{folder}{which}.crt")).unwrap();
    let key = PrivateKeyDer::from_pem_file(format!("{folder}{which}.key")).unwrap();
    let fingerprint = sha2::Sha256::digest(cert.as_ref()).to_vec();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![cert], key)
    .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(tcp).await else {
                    return;
                };
                let mut buffer = vec![0; 4096];
                let _ = tls.read(&mut buffer).await;
                let body = r#"{"ok":true}"#;
                let _ = tls
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
                let _ = tls.shutdown().await;
            });
        }
    });
    (format!("https://localhost:{port}"), fingerprint)
}

fn get() -> Request<'static> {
    Request {
        method: "GET",
        path: "/",
        headers: &[],
        json: None,
        form: None,
    }
}

#[tokio::test]
async fn an_apps_own_certificate_is_trusted_only_once_confirmed_and_only_that_one() {
    let (address, fingerprint) = https_app("test-app").await;
    let at = AppAddress::parse_connection(&address).unwrap();
    // Not trusted by the system: refused.
    let plain = bottleship::fetch::send(&at, &get()).await;
    assert!(
        matches!(plain, Err(FetchError::Unreachable(_))),
        "{plain:?}"
    );
    // What the admin is shown to confirm.
    let shown = bottleship::fetch::certificate_of(&at).await.unwrap();
    assert_eq!(shown, fingerprint);
    // Confirmed: it works.
    let answer = bottleship::fetch::send_trusting(&at, &get(), Some(&shown))
        .await
        .unwrap();
    assert_eq!(answer.status, 200);
    // Another certificate at the same address: stopped, nothing sent.
    let (other_address, _) = https_app("test-app-other").await;
    let other = AppAddress::parse_connection(&other_address).unwrap();
    let changed = bottleship::fetch::send_trusting(&other, &get(), Some(&shown)).await;
    assert_eq!(changed, Err(FetchError::CertificateChanged));
}

#[tokio::test]
async fn old_widget_tiles_move_onto_connections_and_their_keys_with_them() {
    let (db, auth, _folder) = database().await;
    let sealer = auth.widget_sealer();
    // Four tiles from before step 29: two for one Sonarr with one key, one
    // for the same Sonarr with another key, and one whose key won't open.
    let seal = |tile: i64, key: &str| sealer.seal(tile, key).unwrap();
    let rows: Vec<(i64, &str, &str, Option<Vec<u8>>)> = vec![
        (1, "sonarr", "http://sonarr:8989", Some(seal(1, "key-one"))),
        (2, "sonarr", "http://sonarr:8989", Some(seal(2, "key-one"))),
        (3, "sonarr", "http://sonarr:8989", Some(seal(3, "key-two"))),
        (
            4,
            "radarr",
            "http://radarr:7878",
            Some(seal(99, "for another tile")),
        ),
    ];
    db.call(move |db| {
        db.execute(
            "INSERT INTO dashboards (id, name, created_at) VALUES (1, 'Home', 0)",
            [],
        )?;
        for (tile, service, address, secret) in rows {
            db.execute(
                "INSERT INTO tiles (id, dashboard_id, kind, title) VALUES (?1, 1, 'widget', 'W')",
                [tile],
            )?;
            db.execute(
                "INSERT INTO widgets (tile_id, service, fetch_from, secret, needs_move)
                 VALUES (?1, ?2, ?3, ?4, 1)",
                (tile, service, address, secret),
            )?;
        }
        Ok(())
    })
    .await
    .unwrap();
    let connections = Connections::new(db.clone(), sealer.clone());
    assert_eq!(connections.move_old_tiles(now()).await.unwrap(), 4);
    assert_eq!(connections.move_old_tiles(now()).await.unwrap(), 0, "once");
    let list = connections.list().await.unwrap();
    let names: Vec<&str> = list.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["Radarr", "Sonarr", "Sonarr 2"]);
    let tiles: Vec<i64> = list.iter().map(|c| c.tiles).collect();
    assert_eq!(tiles, vec![1, 2, 1]);
    let key_of = |name: &str| list.iter().find(|c| c.name == name).unwrap().id;
    let (_, sonarr) = connections.target(key_of("Sonarr")).await.unwrap().unwrap();
    assert_eq!(sonarr, Ok(Some("key-one".to_string())));
    let (_, sonarr_2) = connections
        .target(key_of("Sonarr 2"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sonarr_2, Ok(Some("key-two".to_string())));
    let (_, radarr) = connections.target(key_of("Radarr")).await.unwrap().unwrap();
    assert_eq!(
        radarr,
        Ok(None),
        "a key that wouldn't open moves without one"
    );
    // A removed connection isn't brought back at the next start (review).
    let radarr_id = key_of("Radarr");
    db.call(move |db| {
        db.execute("DELETE FROM app_connections WHERE id = ?1", [radarr_id])?;
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(connections.move_old_tiles(now()).await.unwrap(), 0);
    assert!(connections.get(radarr_id).await.unwrap().is_none());
    // No tile keeps a key of its own.
    let left: i64 = db
        .read(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM widgets WHERE secret IS NOT NULL",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_key_is_never_opened_for_another_address() {
    let (db, auth, _folder) = database().await;
    let sealer = auth.widget_sealer();
    let sealed = sealer.seal_connection(1, "the-key").unwrap();
    db.call(move |db| {
        db.execute(
            "INSERT INTO app_connections (id, name, kind, address, secret, secret_for, created_at)
             VALUES (1, 'Sonarr', 'sonarr', 'http://elsewhere:8989', ?1, 'http://sonarr:8989', 0)",
            [sealed],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let connections = Connections::new(db, sealer);
    let (_, secret) = connections.target(1).await.unwrap().unwrap();
    assert_eq!(secret, Ok(None));
}

#[tokio::test]
async fn a_plugins_blocks_are_drawn_only_while_it_holds_the_capabilities() {
    let (db, auth, _folder) = database().await;
    auth.install_plugin_files(goals_files(), now())
        .await
        .unwrap();
    let holder = Holder::Plugin("goals".into());
    let grants = db
        .read({
            let holder = holder.clone();
            move |db| bottleship::capabilities::grants_of(db, &holder)
        })
        .await
        .unwrap();
    assert_eq!(
        grants,
        vec![
            Grant::new(Capability::DrawBlocks, ""),
            Grant::new(Capability::ReadCollection, "own"),
        ]
    );
    // Goals arrives switched off; switched on, its shape is drawn.
    db.call(|db| {
        db.execute("UPDATE plugins SET enabled = 1 WHERE key = 'goals'", [])?;
        Ok(())
    })
    .await
    .unwrap();
    assert!(!auth.plugin_shapes().await.unwrap().is_empty());
    db.call(|db| {
        db.execute(
            "DELETE FROM capability_grants WHERE capability = 'draw_blocks'",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    assert!(auth.plugin_shapes().await.unwrap().is_empty());
}

#[tokio::test]
async fn events_reach_only_holders_granted_that_kind() {
    let (db, auth, _folder) = database().await;
    let events = Events::new(db.clone());
    let listener = Holder::Plugin("listener".into());
    let mut heard = events.subscribe(listener.clone());
    db.call({
        let listener = listener.clone();
        move |db| {
            bottleship::capabilities::set_grants(
                db,
                &listener,
                &[Grant::new(Capability::HearEvents, "member_joined")],
                0,
            )
        }
    })
    .await
    .unwrap();
    // A member joins and leaves: only the join may be heard.
    auth.create_first_admin("Sam", "correct horse battery", now())
        .await
        .unwrap();
    let delivered = events.deliver().await.unwrap();
    assert!(delivered >= 1);
    let event = tokio::time::timeout(Duration::from_secs(2), heard.next())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(event.kind, EventKind::MemberJoined);
    assert_eq!(event.subject, "Sam");
    // Delivered events are gone from the outbox.
    assert_eq!(events.deliver().await.unwrap(), 0);
    // An event of a kind it wasn't granted never arrives.
    db.call(|db| {
        bottleship::events::record(db, EventKind::BackupFailed, "scheduled", 0)?;
        Ok(())
    })
    .await
    .unwrap();
    events.deliver().await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(300), heard.next())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_removed_connections_number_is_never_reused_and_its_grants_go() {
    let (db, _auth, _folder) = database().await;
    let reused = db
        .call(|db| {
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at)
                 VALUES ('A', 'other', 'http://a:1', 0)",
                [],
            )?;
            let first = db.last_insert_rowid();
            db.execute(
                "INSERT INTO capability_grants (holder_kind, holder, capability, target, granted_at)
                 VALUES ('plugin', 'p', 'ask_app', ?1, 0)",
                [first.to_string()],
            )?;
            db.execute("DELETE FROM app_connections WHERE id = ?1", [first])?;
            let grants: i64 =
                db.query_row("SELECT COUNT(*) FROM capability_grants", [], |row| {
                    row.get(0)
                })?;
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at)
                 VALUES ('B', 'other', 'http://b:1', 0)",
                [],
            )?;
            Ok((first, db.last_insert_rowid(), grants))
        })
        .await
        .unwrap();
    let (first, second, grants) = reused;
    assert_ne!(first, second);
    assert_eq!(grants, 0);
}

// ----- step 31: which integration is in use ---------------------------------------

#[tokio::test]
async fn a_plugins_integration_replaces_the_built_in_one_until_it_goes() {
    use bottleship::integrations::registry::{self, Source};
    let (db, _auth, _folder) = database().await;
    let mut mine: serde_json::Value =
        serde_json::from_str(include_str!("../integrations/sonarr.json")).unwrap();
    mine["version"] = "9.9.9".into();
    // Only a built-in file may carry a privacy sheet.
    mine.as_object_mut().unwrap().remove("privacy");
    let mine = mine.to_string();
    let source_of = |list: &[registry::Available]| {
        list.iter()
            .find(|item| item.integration.key == "sonarr")
            .map(|item| (item.source.clone(), item.integration.version.clone()))
    };
    // Built in to start with.
    let list = db.read(registry::available).await.unwrap();
    assert_eq!(source_of(&list), Some((Source::BuiltIn, "1.1.0".into())));
    // A plugin brings its own, but without the capability it isn't used.
    db.call(move |db| {
        db.execute(
            "INSERT INTO plugins (key, name, version, interface, manifest, enabled, installed_at)
             VALUES ('mine', 'Mine', '1', 1, '{}', 1, 0)",
            [],
        )?;
        db.execute(
            "INSERT INTO plugin_files (plugin, path, kind, content_type, data)
             VALUES ('mine', 'integrations/sonarr.json', 'integration', 'application/json', ?1)",
            [mine.as_bytes()],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let list = db.read(registry::available).await.unwrap();
    assert_eq!(source_of(&list), Some((Source::BuiltIn, "1.1.0".into())));
    // With the capability, it replaces the built-in one.
    db.call(|db| {
        bottleship::capabilities::set_grants(
            db,
            &Holder::Plugin("mine".into()),
            &[Grant::new(Capability::AskApp, "kind:sonarr")],
            0,
        )
    })
    .await
    .unwrap();
    let list = db.read(registry::available).await.unwrap();
    assert_eq!(
        source_of(&list),
        Some((Source::Plugin("mine".into()), "9.9.9".into()))
    );
    // Removing the plugin brings the built-in one back.
    db.call(|db| {
        db.execute("DELETE FROM plugins WHERE key = 'mine'", [])?;
        Ok(())
    })
    .await
    .unwrap();
    let list = db.read(registry::available).await.unwrap();
    assert_eq!(source_of(&list), Some((Source::BuiltIn, "1.1.0".into())));
}

#[tokio::test]
async fn a_switched_off_integration_isnt_used() {
    use bottleship::integrations::registry;
    let (db, _auth, _folder) = database().await;
    assert!(
        db.read(|db| registry::find(db, "radarr"))
            .await
            .unwrap()
            .is_some()
    );
    db.call(|db| registry::set_switch(db, "radarr", false, 0))
        .await
        .unwrap();
    assert!(
        db.read(|db| registry::find(db, "radarr"))
            .await
            .unwrap()
            .is_none()
    );
    // Only built-in ones have a switch.
    assert!(
        !db.call(|db| registry::set_switch(db, "nonesuch", false, 0))
            .await
            .unwrap()
    );
    db.call(|db| registry::set_switch(db, "radarr", true, 0))
        .await
        .unwrap();
    assert!(
        db.read(|db| registry::find(db, "radarr"))
            .await
            .unwrap()
            .is_some()
    );
}

/// The library's Goals plugin's files (step 32: no longer built in).
fn goals_files() -> Vec<(String, Vec<u8>)> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/library/goals/");
    ["plugin.json", "collections/goal.json", "style.css"]
        .iter()
        .map(|path| {
            (
                (*path).to_string(),
                std::fs::read(format!("{root}{path}")).unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_certificate_is_checked_as_of_a_later_day() {
    use bottleship::alerts::checks::{CertCheck, certificate_in};
    let (address, _) = https_app("test-app-leaf").await;
    let port: u16 = address.rsplit(':').next().unwrap().parse().unwrap();
    let roots = || {
        let mut roots = rustls::RootCertStore::empty();
        let authority = CertificateDer::from_pem_file(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/test-alerts-ca.crt"
        ))
        .unwrap();
        roots.add(authority).unwrap();
        roots
    };
    // Good for ten years: fine in two weeks, run out in eleven years.
    assert_eq!(
        certificate_in("localhost", port, 14, Some(roots())).await,
        CertCheck::Fine
    );
    assert_eq!(
        certificate_in("localhost", port, 11 * 365, Some(roots())).await,
        CertCheck::RunsOut
    );
    // An authority nobody trusts: can't tell, never "runs out".
    assert!(matches!(
        certificate_in(
            "localhost",
            port,
            11 * 365,
            Some(rustls::RootCertStore::empty())
        )
        .await,
        CertCheck::Unknown(_)
    ));
}

#[tokio::test]
async fn a_watched_apps_certificate_running_out_is_an_alert() {
    use bottleship::alerts::checks::watched_apps_running_out;
    use bottleship::events::EventKind;
    use bottleship::uptime::Target;
    let (address, _) = https_app("test-app-leaf").await;
    let roots = || {
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(
                CertificateDer::from_pem_file(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/data/test-alerts-ca.crt"
                ))
                .unwrap(),
            )
            .unwrap();
        Some(roots)
    };
    let app = Target {
        address,
        name: "Immich".into(),
        trusted: None,
        health: None,
        timing: Default::default(),
        exact: false,
        login: None,
    };
    let twice = vec![app.clone(), app.clone()];
    // Good for ten years: nothing in two weeks; in eleven years, one alert,
    // though uptime lists the address twice.
    assert!(
        watched_apps_running_out(&twice, &[], [14, 3], roots)
            .await
            .is_empty()
    );
    let found = watched_apps_running_out(&twice, &[], [11 * 365, 3], roots).await;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, EventKind::CertExpiring);
    assert!(
        found[0].1.starts_with("Immich (localhost): within"),
        "{}",
        found[0].1
    );
    // Bottleship's own host is checked already; a confirmed certificate, plain
    // http, and a machine with its own can't be told.
    assert!(
        watched_apps_running_out(&twice, &["localhost".into()], [11 * 365, 3], roots)
            .await
            .is_empty()
    );
    let confirmed = Target {
        trusted: Some(vec![1, 2, 3]),
        ..app.clone()
    };
    let plain = Target {
        address: app.address.replace("https://", "http://"),
        ..app.clone()
    };
    assert!(
        watched_apps_running_out(&[confirmed, plain], &[], [11 * 365, 3], roots)
            .await
            .is_empty()
    );
    let (own, _) = https_app("test-app").await;
    let nas = Target {
        address: own,
        name: "NAS".into(),
        trusted: None,
        health: None,
        timing: Default::default(),
        exact: false,
        login: None,
    };
    assert!(
        watched_apps_running_out(&[nas], &[], [11 * 365, 3], roots)
            .await
            .is_empty()
    );
}

/// Needs the internet: a real public certificate, checked with the system's
/// trusted certificates (`cargo test -- --ignored`).
#[tokio::test]
#[ignore = "needs the internet"]
async fn a_real_public_certificate_is_checked() {
    use bottleship::alerts::checks::{CertCheck, certificate_in};
    assert_eq!(
        certificate_in("github.com", 443, 14, None).await,
        CertCheck::Fine
    );
    // Public certificates last at most about 13 months.
    assert_eq!(
        certificate_in("github.com", 443, 400, None).await,
        CertCheck::RunsOut
    );
}

#[tokio::test]
async fn an_https_machine_with_its_own_certificate_counts_as_up() {
    // Like Proxmox or a NAS: a certificate nobody confirmed. Its handshake
    // finishing is enough for an uptime check (step 40).
    let (address, _) = https_app("test-app").await;
    let target = bottleship::uptime::Target {
        address,
        name: "NAS".into(),
        trusted: None,
        health: None,
        timing: Default::default(),
        exact: false,
        login: None,
    };
    assert!(bottleship::uptime::check(&target).await.0);
    let nothing = bottleship::uptime::Target {
        address: "https://127.0.0.1:9".into(),
        name: "Gone".into(),
        trusted: None,
        health: None,
        timing: Default::default(),
        exact: false,
        login: None,
    };
    assert!(!bottleship::uptime::check(&nothing).await.0);
}
