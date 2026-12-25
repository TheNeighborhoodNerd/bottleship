//! The official plugin library (step 32, s53): a pretend library on
//! localhost over https, signed with a test key.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine;
use bottleship::library::{Library, LibraryRefused};
use ring::signature::{Ed25519KeyPair, KeyPair};
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use sha2::Digest;

const ZIP: &[u8] = b"pretend plugin zip";

fn signer() -> (Ed25519KeyPair, String) {
    let pair = Ed25519KeyPair::from_seed_unchecked(&[9u8; 32]).unwrap();
    let public =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
    (pair, public)
}

fn list(zip: &[u8]) -> String {
    format!(
        r#"{{"format":1,"serial":1,"made":"2026-11-18T08:00:00Z","plugins":[{{"key":"goals","name":"Goals","version":"1.0.0","file":"goals-1.0.0.zip","sha256":"{}","bytes":{}}}]}}"#,
        bottleship::auth::hex(&sha2::Sha256::digest(zip)),
        zip.len()
    )
}

/// Serves `files` by path over https; gives the address and the
/// certificate's fingerprint.
async fn serve(files: HashMap<String, Vec<u8>>) -> (String, Vec<u8>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    let cert = CertificateDer::from_pem_file(format!("{folder}test-app.crt")).unwrap();
    let key = PrivateKeyDer::from_pem_file(format!("{folder}test-app.key")).unwrap();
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
    let files = Arc::new(files);
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let (acceptor, files) = (acceptor.clone(), files.clone());
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(tcp).await else {
                    return;
                };
                let mut buffer = vec![0; 4096];
                let n = tls.read(&mut buffer).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buffer[..n]).to_string();
                let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                let answer = match files.get(&path) {
                    Some(body) => {
                        let mut out = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        out.extend_from_slice(body);
                        out
                    }
                    None => {
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_vec()
                    }
                };
                let _ = tls.write_all(&answer).await;
                let _ = tls.shutdown().await;
            });
        }
    });
    (format!("https://localhost:{port}/lib"), fingerprint)
}

async fn database() -> (bottleship::db::Db, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let config = bottleship::config::Config::with_data_dir(folder.path().to_path_buf());
    (bottleship::db::open(&config).await.unwrap(), folder)
}

async fn library(index: String, signature: Vec<u8>, zip: &[u8]) -> Library {
    let (_, public) = signer();
    let files = HashMap::from([
        ("/lib/index.json".to_string(), index.into_bytes()),
        ("/lib/index.json.sig".to_string(), signature),
        ("/lib/goals-1.0.0.zip".to_string(), zip.to_vec()),
    ]);
    let (address, fingerprint) = serve(files).await;
    Library::for_tests(&address, &public, fingerprint)
}

#[tokio::test]
async fn a_signed_library_is_listed_and_its_plugin_fetched() {
    let (db, _folder) = database().await;
    let (pair, _) = signer();
    let index = list(ZIP);
    let signature = pair.sign(index.as_bytes()).as_ref().to_vec();
    let library = library(index, signature, ZIP).await;
    let checked = library.check(&db).await.unwrap();
    assert_eq!(checked.plugins[0].key, "goals");
    assert_eq!(library.get_plugin(&db, "goals").await.unwrap().1, ZIP);
    assert_eq!(
        library.get_plugin(&db, "nonesuch").await,
        Err(LibraryRefused::NotListed)
    );
}

#[tokio::test]
async fn a_list_signed_by_anyone_else_is_refused() {
    let (db, _folder) = database().await;
    let other = Ed25519KeyPair::from_seed_unchecked(&[1u8; 32]).unwrap();
    let index = list(ZIP);
    let signature = other.sign(index.as_bytes()).as_ref().to_vec();
    let library = library(index, signature, ZIP).await;
    assert_eq!(library.check(&db).await, Err(LibraryRefused::BadSignature));
    assert_eq!(
        library.get_plugin(&db, "goals").await,
        Err(LibraryRefused::BadSignature)
    );
}

#[tokio::test]
async fn a_swapped_zip_is_refused() {
    let (db, _folder) = database().await;
    let (pair, _) = signer();
    let index = list(ZIP);
    let signature = pair.sign(index.as_bytes()).as_ref().to_vec();
    let library = library(index, signature, b"pretend plugin zap").await;
    assert_eq!(
        library.get_plugin(&db, "goals").await,
        Err(LibraryRefused::WrongFile)
    );
}

#[tokio::test]
async fn an_address_that_isnt_https_or_doesnt_answer_is_said_so() {
    let (db, _folder) = database().await;
    assert_eq!(
        Library::new("http://example.com").check(&db).await,
        Err(LibraryRefused::Address)
    );
    assert!(matches!(
        Library::new("https://127.0.0.1:9").check(&db).await,
        Err(LibraryRefused::Unreachable(_))
    ));
}

/// Theme downloads (0.0.6): a list with one theme whose package is `zip`.
async fn themes(zip: &[u8], key: &Ed25519KeyPair) -> bottleship::theme::downloads::Downloads {
    use sha2::Digest;
    let hash = |bytes: &[u8]| {
        sha2::Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let (licence, picture) = (b"Ask Robin.".as_slice(), b"not a picture".as_slice());
    let list = serde_json::json!({ "format": 1, "serial": 1, "made": "2026-12-24", "themes": [{
        "key": "harbour-lights", "name": "Harbour Lights", "description": "Lamps.",
        "artist": "Robin", "versions": [{
            "version": "1.0.0", "needs": "0.0.1", "published": "2026-12-24",
            "file": "lights.zip", "bytes": zip.len(), "sha256": hash(zip),
            "licence": "All rights reserved",
            "licence_file": { "file": "lights.txt", "bytes": licence.len(), "sha256": hash(licence) },
            "previews": [{ "name": "Night", "file": "night.webp",
                "bytes": picture.len(), "sha256": hash(picture) }],
        }],
    }]})
    .to_string()
    .into_bytes();
    let signature = key.sign(&list).as_ref().to_vec();
    let files = HashMap::from([
        ("/lib/themes.json".to_string(), list),
        ("/lib/themes.json.sig".to_string(), signature),
        ("/lib/lights.zip".to_string(), zip.to_vec()),
        ("/lib/lights.txt".to_string(), licence.to_vec()),
        ("/lib/night.webp".to_string(), picture.to_vec()),
    ]);
    let (address, fingerprint) = serve(files).await;
    let (_, public) = signer();
    let files = Library::for_tests(&address, &public, fingerprint);
    bottleship::theme::downloads::Downloads::for_tests(files)
}

#[tokio::test]
async fn listed_themes_are_shown_and_a_bad_package_or_picture_is_refused() {
    use bottleship::theme::downloads::Refused;
    let (db, _folder) = database().await;
    let (pair, _) = signer();
    let themes = themes(b"no zip at all", &pair).await;
    assert!(themes.site().starts_with("localhost:"), "{}", themes.site());
    let list = themes.recent_list(&db).await.unwrap();
    let version = &list.themes[0].versions[0];
    assert_eq!(themes.licence(version).await.unwrap(), "Ask Robin.");
    assert_eq!(
        themes.preview(&version.previews[0]).await,
        Err(LibraryRefused::WrongFile.into())
    );
    assert!(matches!(
        themes.theme(&db, "harbour-lights").await,
        Err(Refused::Package(_))
    ));
    assert!(matches!(
        themes.theme(&db, "nonesuch").await,
        Err(Refused::Files(LibraryRefused::NotListed))
    ));
}

#[tokio::test]
async fn a_list_of_themes_signed_by_anyone_else_is_refused() {
    let (db, _folder) = database().await;
    let other = Ed25519KeyPair::from_seed_unchecked(&[1u8; 32]).unwrap();
    let themes = themes(b"zip", &other).await;
    assert_eq!(
        themes.recent_list(&db).await,
        Err(LibraryRefused::BadSignature.into())
    );
}

#[tokio::test]
async fn a_full_disk_is_not_told_as_a_site_that_did_not_answer() {
    use bottleship::theme::downloads::Refused;
    let (db, _folder) = database().await;
    let (pair, _) = signer();
    let themes = themes(b"zip", &pair).await;
    db.call(|db| {
        db.execute_batch(
            "CREATE TRIGGER no_room BEFORE INSERT ON settings
             BEGIN SELECT RAISE(ABORT, 'database or disk is full'); END",
        )
    })
    .await
    .unwrap();
    let refused = themes.list(&db).await.unwrap_err();
    assert!(matches!(refused, Refused::NotSaved(_)), "{refused:?}");
    assert!(refused.detail().unwrap().contains("disk is full"));
}

#[tokio::test]
async fn each_key_has_its_own_highest_list_number() {
    let (db, _folder) = database().await;
    let (pair, public) = signer();
    let seen = |setting: String| {
        let db = db.clone();
        async move {
            db.call(move |db| {
                db.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, '9000000000')",
                    [setting],
                )
            })
            .await
            .unwrap();
        }
    };
    // Another list's high number doesn't make this one look old.
    seen("themes_serial".to_string()).await;
    seen("themes_serial:another".to_string()).await;
    assert!(themes(b"zip", &pair).await.list(&db).await.is_ok());
    db.call(|db| db.execute("DELETE FROM settings WHERE key LIKE 'themes_serial%'", []))
        .await
        .unwrap();
    // Its own does.
    seen(["themes_serial:", public.as_str()].concat()).await;
    assert_eq!(
        themes(b"zip", &pair).await.list(&db).await,
        Err(LibraryRefused::Older.into())
    );
}

#[test]
fn themes_are_offered_only_with_a_key_to_check_them() {
    use bottleship::theme::downloads::Downloads;
    assert!(Downloads::configured(Some("https://example.com/themes"), None).is_none());
    let (_, public) = signer();
    // With nothing set it is Bottleship's own list, with the key built in.
    let own = Downloads::configured(None, None).unwrap();
    assert_eq!(own.site(), "bottleship.tech");
    assert!(Downloads::configured(None, Some(&public)).is_none());
    let themes = Downloads::configured(Some("https://example.com/themes"), Some(&public)).unwrap();
    assert_eq!(themes.site(), "example.com");
}
