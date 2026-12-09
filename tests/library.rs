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
