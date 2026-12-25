//! Sign-in services, against a pretend one on a free local port: its
//! published settings, keys and token address, and ID tokens signed with a
//! key made for each test.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{Arc, Mutex};

use jsonwebtoken::{EncodingKey, Header, encode};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;
use crate::auth::{Auth, SecretKey};
use crate::config::Config;

const CLIENT: &str = "bottleship-client";
const SECRET: &str = "very secret value 123";
const BACK: &str = "http://bottleship.home/login/with/back";
const NOW: i64 = 1_800_000_000;

struct Signer {
    pkcs8: Vec<u8>,
    x: String,
}

fn signer() -> Signer {
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
    let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    Signer {
        x: URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()),
        pkcs8: pkcs8.as_ref().to_vec(),
    }
}

impl Signer {
    fn sign(&self, claims: &serde_json::Value) -> String {
        self.sign_with_kid(claims, Some("k1"))
    }

    fn sign_with_kid(&self, claims: &serde_json::Value, kid: Option<&str>) -> String {
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = kid.map(str::to_string);
        encode(&header, claims, &EncodingKey::from_ed_der(&self.pkcs8)).unwrap()
    }
}

#[derive(Clone)]
struct Pretend {
    address: String,
    /// What the token address answers with.
    id_token: Arc<Mutex<String>>,
    /// Every request it got.
    seen: Arc<Mutex<Vec<String>>>,
}

/// A pretend sign-in service. `issuer_says`: the issuer it publishes
/// (normally its own address).
async fn pretend(key_x: &str, issuer_says: Option<&str>) -> Pretend {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let made = Pretend {
        address: address.clone(),
        id_token: Arc::new(Mutex::new(String::new())),
        seen: Arc::new(Mutex::new(Vec::new())),
    };
    let served = made.clone();
    let issuer = issuer_says.map_or_else(|| address.clone(), str::to_string);
    let jwks = json!({"keys": [{"kty": "OKP", "crv": "Ed25519", "x": key_x, "kid": "k1", "alg": "EdDSA", "use": "sig"}]})
        .to_string();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = vec![0; 16384];
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            served.seen.lock().unwrap().push(request.clone());
            let line = request.lines().next().unwrap_or("").to_string();
            let (status, body) = if line.starts_with("GET /.well-known/openid-configuration ") {
                (
                    "200 OK",
                    json!({
                        "issuer": issuer,
                        "authorization_endpoint": format!("{}/authorize", served.address),
                        "token_endpoint": format!("{}/token", served.address),
                        "jwks_uri": format!("{}/jwks", served.address),
                        "token_endpoint_auth_methods_supported": ["client_secret_basic"],
                        "code_challenge_methods_supported": ["S256"],
                    })
                    .to_string(),
                )
            } else if line.starts_with("GET /jwks ") {
                ("200 OK", jwks.clone())
            } else if line.starts_with("POST /token ") {
                if request.contains("code=refused") {
                    (
                        "400 Bad Request",
                        r#"{"error":"invalid_grant"}"#.to_string(),
                    )
                } else {
                    let token = served.id_token.lock().unwrap().clone();
                    (
                        "200 OK",
                        json!({"access_token": "a", "token_type": "Bearer", "id_token": token})
                            .to_string(),
                    )
                }
            } else {
                ("404 Not Found", String::new())
            };
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    });
    made
}

async fn oidc() -> (Oidc, Db, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let db = crate::db::open(&Config::with_data_dir(folder.path()))
        .await
        .unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    (Oidc::new(db.clone(), auth.provider_sealer()), db, folder)
}

fn new_provider(issuer: &str) -> NewProvider {
    NewProvider {
        issuer: issuer.to_string(),
        client_id: CLIENT.to_string(),
        secret: SECRET.to_string(),
        label: "Pocket".to_string(),
        new_people: false,
        email_domains: Vec::new(),
    }
}

fn query_value(address: &str, name: &str) -> String {
    let query = address.split_once('?').unwrap().1;
    form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
        .unwrap()
}

/// Claims as a good service would send them for this sign-in.
fn claims(issuer: &str, nonce: &str) -> serde_json::Value {
    let now = crate::web::now();
    json!({
        "iss": issuer, "aud": CLIENT, "sub": "user-42", "nonce": nonce,
        "iat": now, "exp": now + 300,
        "preferred_username": "pia", "email": "pia@example.com", "email_verified": true,
    })
}

struct Ready {
    oidc: Oidc,
    _folder: tempfile::TempDir,
    service: Pretend,
    signer: Signer,
    id: i64,
}

async fn ready() -> Ready {
    let signer = signer();
    let service = pretend(&signer.x, None).await;
    let (oidc, _db, folder) = oidc().await;
    let id = oidc.add(new_provider(&service.address), NOW).await.unwrap();
    Ready {
        oidc,
        _folder: folder,
        service,
        signer,
        id,
    }
}

impl Ready {
    /// Starts a sign-in; the service will answer with `make(claims)`.
    async fn start_with(
        &self,
        make: impl FnOnce(serde_json::Value) -> String,
    ) -> (Started, String) {
        let started = self.oidc.start(self.id, None, BACK, NOW).await.unwrap();
        let nonce = query_value(&started.go_to, "nonce");
        let state = query_value(&started.go_to, "state");
        *self.service.id_token.lock().unwrap() = make(claims(&self.service.address, &nonce));
        (started, state)
    }

    async fn finish(&self, started: &Started, state: &str) -> Result<Finished, FinishFailed> {
        self.oidc
            .finish(&started.browser_token, state, Some("code-1"), BACK, NOW + 5)
            .await
    }
}

#[tokio::test]
async fn a_good_sign_in_gives_the_person_and_uses_pkce_and_the_secret() {
    let ready = ready().await;
    let (started, state) = ready.start_with(|claims| ready.signer.sign(&claims)).await;
    let go = &started.go_to;
    assert!(go.starts_with(&format!("{}/authorize?", ready.service.address)));
    assert_eq!(query_value(go, "code_challenge_method"), "S256");
    assert_eq!(query_value(go, "redirect_uri"), BACK);
    assert_eq!(query_value(go, "client_id"), CLIENT);
    assert!(!go.contains(SECRET) && !go.contains("code_verifier"));
    let finished = ready.finish(&started, &state).await.unwrap();
    assert_eq!(finished.provider.id, ready.id);
    assert_eq!(finished.account_id, None);
    assert_eq!(
        finished.person,
        Person {
            subject: "user-42".into(),
            username: Some("pia".into()),
            confirmed_email: Some("pia@example.com".into()),
        }
    );
    // The token request: the verifier matches the challenge, the secret in
    // the Authorization header, the same address to come back to.
    let seen = ready.service.seen.lock().unwrap().clone();
    let token_request = seen.iter().find(|r| r.starts_with("POST /token ")).unwrap();
    let body = token_request.split("\r\n\r\n").nth(1).unwrap();
    let verifier = form_urlencoded::parse(body.as_bytes())
        .find(|(key, _)| key == "code_verifier")
        .unwrap()
        .1
        .into_owned();
    assert_eq!(
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
        query_value(go, "code_challenge")
    );
    let basic = STANDARD.encode(format!("{CLIENT}:{}", "very+secret+value+123"));
    assert!(
        token_request
            .to_lowercase()
            .contains(&format!("authorization: basic {}", basic.to_lowercase())),
        "{token_request}"
    );
    assert!(!body.contains("client_secret"));
}

#[tokio::test]
async fn a_sign_in_is_used_once_and_only_by_its_own_browser() {
    let ready = ready().await;
    let (started, state) = ready.start_with(|claims| ready.signer.sign(&claims)).await;
    // Another browser (another cookie) gets nothing.
    let other = ready
        .oidc
        .finish("another-browser", &state, Some("code-1"), BACK, NOW)
        .await;
    assert_eq!(other, Err(FinishFailed::NothingWaiting));
    assert!(ready.finish(&started, &state).await.is_ok());
    // The same answer again: used up.
    assert_eq!(
        ready.finish(&started, &state).await,
        Err(FinishFailed::NothingWaiting)
    );

    // A wrong state uses it up too.
    let (started, _) = ready.start_with(|claims| ready.signer.sign(&claims)).await;
    assert_eq!(
        ready.finish(&started, "wrong").await,
        Err(FinishFailed::NothingWaiting)
    );
    let (started, state) = ready.start_with(|claims| ready.signer.sign(&claims)).await;
    assert_eq!(
        ready
            .oidc
            .finish(
                &started.browser_token,
                &state,
                Some("code-1"),
                BACK,
                NOW + WAIT_SECONDS
            )
            .await,
        Err(FinishFailed::NothingWaiting),
        "out of time"
    );
}

#[tokio::test]
async fn saying_no_at_the_service_is_declined() {
    let ready = ready().await;
    let (started, state) = ready.start_with(|claims| ready.signer.sign(&claims)).await;
    let declined = ready
        .oidc
        .finish(&started.browser_token, &state, None, BACK, NOW)
        .await;
    assert_eq!(declined, Err(FinishFailed::Declined));
    let (started, state) = ready.start_with(|claims| ready.signer.sign(&claims)).await;
    let refused = ready
        .oidc
        .finish(&started.browser_token, &state, Some("refused"), BACK, NOW)
        .await;
    assert_eq!(refused, Err(FinishFailed::Declined));
}

async fn refused_token(change: impl FnOnce(&mut serde_json::Value, &Signer) -> Option<String>) {
    let ready = ready().await;
    let other = signer();
    let (started, state) = ready
        .start_with(|mut claims| {
            change(&mut claims, &other).unwrap_or_else(|| ready.signer.sign(&claims))
        })
        .await;
    match ready.finish(&started, &state).await {
        Err(FinishFailed::Failed(OidcError::BadToken(_))) => {}
        other => panic!("expected a refused token, got {other:?}"),
    }
}

#[tokio::test]
async fn tokens_failing_any_check_are_refused() {
    // The wrong nonce.
    refused_token(|claims, _| {
        claims["nonce"] = json!("not-the-one");
        None
    })
    .await;
    // No nonce.
    refused_token(|claims, _| {
        claims.as_object_mut().unwrap().remove("nonce");
        None
    })
    .await;
    // Made for another client.
    refused_token(|claims, _| {
        claims["aud"] = json!("someone-else");
        None
    })
    .await;
    // Made for several, with another as `azp`.
    refused_token(|claims, _| {
        claims["aud"] = json!([CLIENT, "someone-else"]);
        claims["azp"] = json!("someone-else");
        None
    })
    .await;
    // Made for several, without `azp`.
    refused_token(|claims, _| {
        claims["aud"] = json!([CLIENT, "someone-else"]);
        None
    })
    .await;
    // From another issuer.
    refused_token(|claims, _| {
        claims["iss"] = json!("http://elsewhere");
        None
    })
    .await;
    // Expired.
    refused_token(|claims, _| {
        claims["exp"] = json!(crate::web::now() - 3600);
        None
    })
    .await;
    // An expiry that isn't a number, or no expiry at all (CVE-2026-25537: jsonwebtoken before
    // 10.3.0 lets a wrong-typed one through unless it is required, which Bottleship does, #255).
    for bad in [
        json!("never"),
        json!("9999999999"),
        json!([]),
        json!({}),
        json!(true),
        json!(null),
    ] {
        refused_token(|claims, _| {
            claims["exp"] = bad;
            None
        })
        .await;
    }
    refused_token(|claims, _| {
        claims.as_object_mut().unwrap().remove("exp");
        None
    })
    .await;
    // Signed with a key the service doesn't publish.
    refused_token(|claims, other| Some(other.sign(claims))).await;
    // Not signed at all.
    refused_token(|claims, _| {
        let head = URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#);
        let body = URL_SAFE_NO_PAD.encode(claims.to_string());
        Some(format!("{head}.{body}."))
    })
    .await;
    // Signed with the client secret (HS256) instead of the service's key.
    refused_token(|claims, _| {
        Some(
            encode(
                &Header::new(Algorithm::HS256),
                claims,
                &EncodingKey::from_secret(SECRET.as_bytes()),
            )
            .unwrap(),
        )
    })
    .await;
}

#[tokio::test]
async fn an_unconfirmed_email_is_not_passed_on() {
    let ready = ready().await;
    let (started, state) = ready
        .start_with(|mut claims| {
            claims["email_verified"] = json!(false);
            ready.signer.sign(&claims)
        })
        .await;
    let finished = ready.finish(&started, &state).await.unwrap();
    assert_eq!(finished.person.confirmed_email, None);
    assert_eq!(finished.person.username.as_deref(), Some("pia"));
}

#[tokio::test]
async fn adding_checks_the_service_and_seals_the_secret() {
    let signer = signer();
    let (oidc, db, _folder) = oidc().await;
    // It calls itself by another address.
    let liar = pretend(&signer.x, Some("http://elsewhere")).await;
    match oidc.add(new_provider(&liar.address), NOW).await {
        Err(AddRefused::Unusable(OidcError::NotOidc(_))) => {}
        other => panic!("{other:?}"),
    }
    // Nothing there.
    assert!(matches!(
        oidc.add(new_provider("http://127.0.0.1:1"), NOW).await,
        Err(AddRefused::Unusable(_))
    ));
    let mut missing = new_provider("http://127.0.0.1:1");
    missing.secret = String::new();
    assert_eq!(oidc.add(missing, NOW).await, Err(AddRefused::MissingField));

    let good = pretend(&signer.x, None).await;
    let id = oidc.add(new_provider(&good.address), NOW).await.unwrap();
    assert_eq!(
        oidc.add(new_provider(&format!("{}/", good.address)), NOW)
            .await,
        Err(AddRefused::AlreadyAdded)
    );
    let stored: Vec<u8> = db
        .call(move |connection| {
            connection.query_row(
                "SELECT sealed_secret FROM login_providers WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&stored).contains(SECRET));
    assert_eq!(oidc.secret(id).await.unwrap(), SECRET);
    assert!(oidc.check(id).await.is_ok());
    oidc.remove(id).await.unwrap();
    assert!(oidc.providers().await.unwrap().is_empty());
}

#[tokio::test]
async fn addresses_bottleship_never_uses() {
    for refused in [
        "ftp://auth.example.com",
        "auth.example.com",
        "https://user:pass@auth.example.com",
    ] {
        assert!(Place::parse(refused).is_err(), "{refused}");
    }
    // Plain http to the internet, and link-local addresses.
    for refused in [
        "http://8.8.8.8/x",
        "https://169.254.169.254/x",
        "http://[fe80::1]/x",
    ] {
        let place = Place::parse(refused).unwrap();
        assert!(
            matches!(place.vetted().await, Err(OidcError::NotAllowed(_))),
            "{refused}"
        );
    }
    // Plain http at home is fine.
    assert!(
        Place::parse("http://127.0.0.1:9/x")
            .unwrap()
            .vetted()
            .await
            .is_ok()
    );
    assert!(
        Place::parse("http://192.168.1.5/x")
            .unwrap()
            .vetted()
            .await
            .is_ok()
    );
}

#[test]
fn email_domains_are_plain_domains() {
    assert_eq!(
        parse_domains("Example.com, @family.org\nexample.com"),
        Some(vec!["example.com".to_string(), "family.org".to_string()])
    );
    assert_eq!(parse_domains(""), Some(Vec::new()));
    for bad in ["not a domain!", "localhost", "a/b.com"] {
        assert_eq!(parse_domains(bad), None, "{bad}");
    }
}

#[tokio::test]
async fn multi_audience_token_with_matching_azp_is_accepted() {
    let ready = ready().await;
    let (started, state) = ready
        .start_with(|mut claims| {
            claims["aud"] = json!([CLIENT, "someone-else"]);
            claims["azp"] = json!(CLIENT);
            ready.signer.sign(&claims)
        })
        .await;
    let finished = ready.finish(&started, &state).await.unwrap();
    assert_eq!(finished.person.subject, "user-42");
}

#[test]
fn encryption_keys_are_excluded_from_jwks_candidates() {
    let sig_key = signer();
    let enc_key = signer();
    let issuer = "https://auth.example.com";
    let nonce = "nonce-1";
    let claims = claims(issuer, nonce);
    let jwks: JwkSet = serde_json::from_value(json!({
        "keys": [
            {"kty": "OKP", "crv": "Ed25519", "x": sig_key.x, "kid": "k1", "alg": "EdDSA", "use": "sig"},
            {"kty": "OKP", "crv": "Ed25519", "x": enc_key.x, "kid": "k2", "alg": "EdDSA", "use": "enc"}
        ]
    }))
    .unwrap();

    // Token signed by the signing key with `kid`: accepted.
    let with_kid = sig_key.sign_with_kid(&claims, Some("k1"));
    assert!(check_id_token(&with_kid, &jwks, issuer, CLIENT, nonce).is_ok());

    // Token signed by the signing key without `kid`: the `use: "enc"` key is ignored.
    let without_kid = sig_key.sign_with_kid(&claims, None);
    assert!(check_id_token(&without_kid, &jwks, issuer, CLIENT, nonce).is_ok());

    // Token signed by the encryption key (both with its `kid` and without): refused.
    let by_enc_with_kid = enc_key.sign_with_kid(&claims, Some("k2"));
    assert!(matches!(
        check_id_token(&by_enc_with_kid, &jwks, issuer, CLIENT, nonce),
        Err(OidcError::BadToken(_))
    ));
    let enc_only_jwks: JwkSet = serde_json::from_value(json!({
        "keys": [
            {"kty": "OKP", "crv": "Ed25519", "x": enc_key.x, "kid": "k2", "alg": "EdDSA", "use": "enc"}
        ]
    }))
    .unwrap();
    let by_enc_without_kid = enc_key.sign_with_kid(&claims, None);
    assert!(matches!(
        check_id_token(&by_enc_without_kid, &enc_only_jwks, issuer, CLIENT, nonce),
        Err(OidcError::BadToken(_))
    ));
}

#[test]
fn jwk_with_mismatched_algorithm_is_refused() {
    let sig_key = signer();
    let issuer = "https://auth.example.com";
    let nonce = "nonce-1";
    let token = sig_key.sign(&claims(issuer, nonce));
    let jwks: JwkSet = serde_json::from_value(json!({
        "keys": [
            {"kty": "OKP", "crv": "Ed25519", "x": sig_key.x, "kid": "k1", "alg": "RS256", "use": "sig"}
        ]
    }))
    .unwrap();
    let result = check_id_token(&token, &jwks, issuer, CLIENT, nonce);
    assert!(
        matches!(result, Err(OidcError::BadToken(ref why)) if why == "signing key algorithm doesn't match the token"),
        "expected algorithm mismatch error, got {result:?}"
    );
}

#[tokio::test]
async fn providers_does_not_wait_on_a_slow_write() {
    let signer = signer();
    let service = pretend(&signer.x, None).await;
    let (oidc, db, _folder) = oidc().await;
    oidc.add(new_provider(&service.address), NOW).await.unwrap();

    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let writer = tokio::spawn(async move {
        db.call(move |_connection| {
            let _ = entered_tx.send(());
            let _ = release_rx.blocking_recv();
            Ok(())
        })
        .await
    });
    entered_rx.await.unwrap();

    // Long, for a busy machine: the lock is held until after this anyway.
    let providers = tokio::time::timeout(Duration::from_secs(30), oidc.providers())
        .await
        .expect("providers() waited on the writer lock")
        .unwrap();
    assert_eq!(providers.len(), 1);
    assert_eq!(providers[0].issuer, service.address);

    let _ = release_tx.send(());
    writer.await.unwrap().unwrap();
}
