//! Signing in with other services that speak OpenID Connect: AuthPortal,
//! Pocket ID, Authentik, Google and the like (roadmap step 19, f56). Bottleship is
//! their *client*.
//!
//! The flow is the standard "authorization code" one, with PKCE, `state`
//! and `nonce`, all single-use and tied to the browser that started it (as
//! Plex PINs are). The ID token's signature, issuer, audience and expiry are
//! checked by the `jsonwebtoken` library with the service's published keys;
//! Bottleship checks the nonce. People are linked by the service's lasting id for
//! them (`sub`), never by name or email.
//!
//! Addresses: a service's address comes only from a two-factor admin. https
//! anywhere; plain http only to addresses on the home network or this
//! machine (Pocket ID often runs there). Bottleship's usual rules for reaching
//! other machines apply (never link-local addresses, never its own back
//! rooms), redirects are never followed, answers have a time limit and a
//! size cap.

#[cfg(test)]
mod tests;

use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{ACCEPT, AUTHORIZATION, CONNECTION, CONTENT_TYPE, HOST, USER_AGENT};
use hyper::{Method, Uri};
use jsonwebtoken::jwk::{JwkSet, PublicKeyUse};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::net::TcpStream;

use crate::auth::{ProviderSealer, new_token, session_fingerprint};
use crate::db::{Db, DbError};
use crate::fetch;

/// How long a sign-in may wait at the service's page.
pub const WAIT_SECONDS: i64 = 10 * 60;
/// The longest Bottleship waits for the service.
const WAIT: Duration = Duration::from_secs(10);
/// The most of an answer Bottleship reads.
const MAX_ANSWER_BYTES: usize = 512 * 1024;
/// Signature kinds Bottleship accepts. Never `none`, and never the `HS…` kinds,
/// which are checked with the client secret rather than the service's keys.
const ALGORITHMS: [Algorithm; 9] = [
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::PS384,
    Algorithm::PS512,
    Algorithm::ES256,
    Algorithm::ES384,
    Algorithm::EdDSA,
];

/// Why talking to a sign-in service didn't work, in words an admin can act
/// on. Never holds a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OidcError {
    Db(String),
    /// The address isn't one Bottleship uses: not http(s), plain http to the
    /// internet, a link-local address, Bottleship's own back rooms.
    NotAllowed(&'static str),
    /// Nothing answered, or not in time.
    Unreachable(String),
    /// It answered, but not as an OpenID Connect service should.
    NotOidc(&'static str),
    /// The service refused Bottleship's client ID or secret, or the code.
    Refused,
    /// The ID token failed a check.
    BadToken(String),
}

impl std::fmt::Display for OidcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Db(detail) => write!(f, "the database: {detail}"),
            Self::NotAllowed(why) => write!(f, "Bottleship doesn't use this address: {why}"),
            Self::Unreachable(detail) => write!(f, "nothing answered ({detail})"),
            Self::NotOidc(what) => write!(f, "it doesn't look like a sign-in service: {what}"),
            Self::Refused => write!(
                f,
                "the service refused Bottleship (check the client ID, the secret and the address it sends people back to)"
            ),
            Self::BadToken(why) => write!(f, "the service's answer failed a check: {why}"),
        }
    }
}

impl From<DbError> for OidcError {
    fn from(error: DbError) -> Self {
        Self::Db(error.to_string())
    }
}

/// Records a problem in the server's log, never a secret.
pub fn log_failure(error: &OidcError) {
    eprintln!("Bottleship couldn't use a sign-in service: {error}");
}

// ----- Addresses ---------------------------------------------------------------------

/// A web address Bottleship may ask.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    tls: bool,
    host: String,
    port: u16,
    /// Path and query, starting with `/`.
    target: String,
}

impl Place {
    fn parse(text: &str) -> Result<Self, OidcError> {
        let uri: Uri = text
            .trim()
            .parse()
            .map_err(|_| OidcError::NotAllowed("not a web address"))?;
        let tls = match uri.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            _ => return Err(OidcError::NotAllowed("it must start with https://")),
        };
        let authority = uri
            .authority()
            .ok_or(OidcError::NotAllowed("not a web address"))?;
        if authority.as_str().contains('@') {
            return Err(OidcError::NotAllowed("a name and password in the address"));
        }
        let host = authority
            .host()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_ascii_lowercase();
        if host.is_empty() {
            return Err(OidcError::NotAllowed("not a web address"));
        }
        let port = authority.port_u16().unwrap_or(if tls { 443 } else { 80 });
        let target = uri
            .path_and_query()
            .map_or("/", |path| path.as_str())
            .to_string();
        Ok(Self {
            tls,
            host,
            port,
            target,
        })
    }

    fn host_header(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        match (self.tls, self.port) {
            (true, 443) | (false, 80) => host,
            _ => format!("{host}:{}", self.port),
        }
    }

    /// The addresses to connect to, checked: Bottleship's usual rules, and plain
    /// http only on the home network or this machine.
    async fn vetted(&self) -> Result<Vec<SocketAddr>, OidcError> {
        let places = fetch::vet(&self.host, self.port)
            .await
            .map_err(|error| match error {
                fetch::FetchError::NotAllowed => {
                    OidcError::NotAllowed("a link-local address, or Bottleship's own back rooms")
                }
                other => OidcError::Unreachable(other.to_string()),
            })?;
        if !self.tls
            && !places
                .iter()
                .all(|place| crate::net::is_home_address(place.ip(), &[]))
        {
            return Err(OidcError::NotAllowed(
                "plain http is only for services on the home network; use https",
            ));
        }
        Ok(places)
    }
}

/// The TLS settings, made once: the system's trusted certificates, and the
/// same `ring` crypto the mail and Plex connections use.
fn tls_config() -> Result<Arc<rustls::ClientConfig>, OidcError> {
    static CONFIG: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = rustls::RootCertStore::empty();
            let found = rustls_native_certs::load_native_certs();
            let (added, _) = roots.add_parsable_certificates(found.certs);
            if added == 0 {
                return Err("this computer has no trusted certificates".to_string());
            }
            let config = rustls::ClientConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .map_err(|error| error.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
            Ok(Arc::new(config))
        })
        .clone()
        .map_err(OidcError::Unreachable)
}

/// One request; the answer's status and body (whole, or refused).
async fn ask(
    place: &Place,
    method: Method,
    headers: &[(hyper::header::HeaderName, String)],
    body: Option<String>,
) -> Result<(u16, String), OidcError> {
    let mut built = hyper::Request::builder()
        .method(method)
        .uri(place.target.as_str())
        .header(HOST, place.host_header())
        .header(CONNECTION, "close")
        .header(ACCEPT, "application/json")
        .header(USER_AGENT, "Bottleship");
    for (name, value) in headers {
        built = built.header(name, value);
    }
    if body.is_some() {
        built = built.header(CONTENT_TYPE, "application/x-www-form-urlencoded");
    }
    let request = built
        .body(Full::new(Bytes::from(body.unwrap_or_default())))
        .map_err(|_| OidcError::NotAllowed("not a web address"))?;
    let place = place.clone();
    let asked = async move {
        let places = place.vetted().await?;
        let tcp = TcpStream::connect(&places[..])
            .await
            .map_err(|error| OidcError::Unreachable(error.kind().to_string()))?;
        let answer = if place.tls {
            let name = rustls_pki_types::ServerName::try_from(place.host.clone())
                .map_err(|_| OidcError::NotAllowed("not a web address"))?;
            let stream = tokio_rustls::TlsConnector::from(tls_config()?)
                .connect(name, tcp)
                .await
                .map_err(|error| OidcError::Unreachable(format!("TLS: {error}")))?;
            fetch::exchange(stream, request, MAX_ANSWER_BYTES).await
        } else {
            fetch::exchange(tcp, request, MAX_ANSWER_BYTES).await
        };
        let (status, body) = answer.map_err(|_| OidcError::NotOidc("the answer wasn't web"))?;
        let body = body.ok_or(OidcError::NotOidc("the answer was too big or cut off"))?;
        Ok((status, String::from_utf8_lossy(&body).into_owned()))
    };
    tokio::time::timeout(WAIT, asked)
        .await
        .map_err(|_| OidcError::Unreachable("no answer in time".to_string()))?
}

async fn get_json<T: for<'de> Deserialize<'de>>(
    place: &Place,
    what: &'static str,
) -> Result<T, OidcError> {
    let (status, body) = ask(place, Method::GET, &[], None).await?;
    if status != 200 {
        return Err(OidcError::NotOidc(what));
    }
    serde_json::from_str(&body).map_err(|_| OidcError::NotOidc(what))
}

// ----- What the service publishes ----------------------------------------------------

/// The parts of the service's published settings Bottleship uses.
#[derive(Debug, Clone, Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    #[serde(default)]
    token_endpoint_auth_methods_supported: Option<Vec<String>>,
    #[serde(default)]
    code_challenge_methods_supported: Option<Vec<String>>,
}

/// The issuer as people type it: no trailing slash, unless that's how the
/// service publishes it (checked against discovery).
fn discovery_place(issuer: &str) -> Result<Place, OidcError> {
    let base = issuer.trim().trim_end_matches('/');
    let place = Place::parse(&format!("{base}/.well-known/openid-configuration"))?;
    if place.target.contains('?') {
        return Err(OidcError::NotAllowed("the address has a ? in it"));
    }
    Ok(place)
}

async fn discover(issuer: &str) -> Result<Discovery, OidcError> {
    let found: Discovery = get_json(&discovery_place(issuer)?, "no published settings").await?;
    // The spec: the published issuer must be exactly the one asked about.
    if found.issuer.trim_end_matches('/') != issuer.trim().trim_end_matches('/') {
        return Err(OidcError::NotOidc(
            "it calls itself by another address (check the address, exactly as the service gives it)",
        ));
    }
    if let Some(methods) = &found.code_challenge_methods_supported
        && !methods.iter().any(|method| method == "S256")
    {
        return Err(OidcError::NotOidc("it doesn't support PKCE (S256)"));
    }
    for address in [
        &found.authorization_endpoint,
        &found.token_endpoint,
        &found.jwks_uri,
    ] {
        Place::parse(address)?;
    }
    Ok(found)
}

async fn keys(discovery: &Discovery) -> Result<JwkSet, OidcError> {
    get_json(&Place::parse(&discovery.jwks_uri)?, "no signing keys").await
}

// ----- Settings ----------------------------------------------------------------------

/// A sign-in service, as an admin set it up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    pub id: i64,
    pub issuer: String,
    pub client_id: String,
    /// The button says "Sign in with {label}".
    pub label: String,
    /// Whether someone with no account yet gets one at their first sign-in.
    pub new_people: bool,
    /// If not empty, new people need a confirmed email at one of these.
    pub email_domains: Vec<String>,
    pub last_problem: Option<String>,
}

/// What an admin typed to add a service.
#[derive(Debug, Clone)]
pub struct NewProvider {
    pub issuer: String,
    pub client_id: String,
    pub secret: String,
    pub label: String,
    pub new_people: bool,
    pub email_domains: Vec<String>,
}

/// Why a service wasn't added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddRefused {
    MissingField,
    LabelTooLong,
    AlreadyAdded,
    BadDomains,
    Unusable(OidcError),
}

/// Email domains, one per line or separated by commas or spaces, lower case.
/// `None` if one isn't a plain domain.
pub fn parse_domains(text: &str) -> Option<Vec<String>> {
    let mut domains = Vec::new();
    for word in text.split(|c: char| c == ',' || c.is_whitespace()) {
        let word = word.trim().trim_start_matches('@').to_ascii_lowercase();
        if word.is_empty() {
            continue;
        }
        let plain = word.contains('.')
            && word.len() <= 253
            && word
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'));
        if !plain {
            return None;
        }
        if !domains.contains(&word) {
            domains.push(word);
        }
    }
    Some(domains)
}

const LABEL_MAX: usize = 40;

fn provider_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Provider> {
    let domains: String = row.get(5)?;
    Ok(Provider {
        id: row.get(0)?,
        issuer: row.get(1)?,
        client_id: row.get(2)?,
        label: row.get(3)?,
        new_people: row.get(4)?,
        email_domains: domains.lines().map(str::to_string).collect(),
        last_problem: row.get(6)?,
    })
}

const PROVIDER_COLUMNS: &str =
    "id, issuer, client_id, label, new_people, email_domains, last_problem";

/// A sign-in started: the browser's cookie value, and where to send it.
#[derive(Debug, Clone)]
pub struct Started {
    pub browser_token: String,
    pub go_to: String,
}

/// A sign-in the service sent back, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub provider: Provider,
    /// Set when a signed-in person was adding this service to their
    /// account.
    pub account_id: Option<i64>,
    pub person: Person,
}

/// The person, as the ID token describes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// The service's lasting id for them: what Bottleship links to.
    pub subject: String,
    /// The name they go by there, if the service gave one.
    pub username: Option<String>,
    /// Their email, only if the service says it is confirmed.
    pub confirmed_email: Option<String>,
}

/// Why finishing a sign-in didn't work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FinishFailed {
    /// This browser has nothing waiting (another browser started it, it ran
    /// out of time, or it was already used).
    NothingWaiting,
    /// The person said no at the service, or the service said no.
    Declined,
    /// The service couldn't be used, or its answer failed a check.
    Failed(OidcError),
}

#[derive(Debug, Deserialize)]
struct TokenAnswer {
    id_token: Option<String>,
}

#[derive(Debug)]
struct Audience {
    multiple: bool,
}

impl<'de> Deserialize<'de> for Audience {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct AudienceVisitor;

        impl<'de> serde::de::Visitor<'de> for AudienceVisitor {
            type Value = Audience;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a string or sequence of strings")
            }

            fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(Audience { multiple: false })
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut count = 0usize;
                while seq.next_element::<String>()?.is_some() {
                    count += 1;
                }
                Ok(Audience {
                    multiple: count > 1,
                })
            }
        }

        deserializer.deserialize_any(AudienceVisitor)
    }
}

#[derive(Debug, Deserialize)]
struct Claims {
    sub: String,
    aud: Audience,
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    azp: Option<String>,
    #[serde(default)]
    preferred_username: Option<String>,
    #[serde(default)]
    email: Option<String>,
    /// A true/false, or (some services) the words "true"/"false".
    #[serde(default)]
    email_verified: Option<serde_json::Value>,
}

/// Sign-in services (step 19).
#[derive(Clone)]
pub struct Oidc {
    db: Db,
    sealer: ProviderSealer,
}

impl Oidc {
    pub fn new(db: Db, sealer: ProviderSealer) -> Self {
        Self { db, sealer }
    }

    pub async fn providers(&self) -> Result<Vec<Provider>, OidcError> {
        Ok(self
            .db
            .read(|connection| {
                connection
                    .prepare(&format!(
                        "SELECT {PROVIDER_COLUMNS} FROM login_providers ORDER BY label, id"
                    ))?
                    .query_map([], provider_from_row)?
                    .collect()
            })
            .await?)
    }

    pub async fn provider(&self, id: i64) -> Result<Option<Provider>, OidcError> {
        Ok(self
            .db
            .read(move |connection| {
                connection
                    .query_row(
                        &format!("SELECT {PROVIDER_COLUMNS} FROM login_providers WHERE id = ?1"),
                        [id],
                        provider_from_row,
                    )
                    .optional()
            })
            .await?)
    }

    /// Adds a service, once its published settings and keys check out.
    pub async fn add(&self, new: NewProvider, now: i64) -> Result<i64, AddRefused> {
        let issuer = new.issuer.trim().trim_end_matches('/').to_string();
        let label = new.label.trim().to_string();
        let client_id = new.client_id.trim().to_string();
        if issuer.is_empty() || client_id.is_empty() || new.secret.is_empty() || label.is_empty() {
            return Err(AddRefused::MissingField);
        }
        if label.chars().count() > LABEL_MAX || label.chars().any(char::is_control) {
            return Err(AddRefused::LabelTooLong);
        }
        if client_id.chars().any(char::is_control) || new.secret.chars().any(char::is_control) {
            return Err(AddRefused::MissingField);
        }
        let discovery = discover(&issuer).await.map_err(AddRefused::Unusable)?;
        keys(&discovery).await.map_err(AddRefused::Unusable)?;
        let sealed = self
            .sealer
            .seal(new.secret.as_bytes(), &issuer)
            .map_err(|_| AddRefused::Unusable(OidcError::Db("no random numbers".into())))?;
        let domains = new.email_domains.join("\n");
        self.db
            .call(move |connection| {
                let exists: bool = connection.query_row(
                    "SELECT EXISTS (SELECT 1 FROM login_providers WHERE issuer = ?1)",
                    [&issuer],
                    |row| row.get(0),
                )?;
                if exists {
                    return Ok(None);
                }
                connection.execute(
                    "INSERT INTO login_providers
                         (issuer, client_id, sealed_secret, label, new_people, email_domains, added_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    rusqlite::params![issuer, client_id, sealed, label, new.new_people, domains, now],
                )?;
                Ok(Some(connection.last_insert_rowid()))
            })
            .await
            .map_err(|error| AddRefused::Unusable(error.into()))?
            .ok_or(AddRefused::AlreadyAdded)
    }

    /// Changes who may come in through a service, and its button.
    pub async fn save_rules(
        &self,
        id: i64,
        label: &str,
        new_people: bool,
        domains: &[String],
    ) -> Result<bool, OidcError> {
        let label = label.trim().to_string();
        if label.is_empty()
            || label.chars().count() > LABEL_MAX
            || label.chars().any(char::is_control)
        {
            return Ok(false);
        }
        let domains = domains.join("\n");
        Ok(self
            .db
            .call(move |connection| {
                connection.execute(
                    "UPDATE login_providers SET label = ?1, new_people = ?2, email_domains = ?3
                     WHERE id = ?4",
                    rusqlite::params![label, new_people, domains, id],
                )
            })
            .await?
            > 0)
    }

    /// Removes a service, and every account's link to it.
    pub async fn remove(&self, id: i64) -> Result<(), OidcError> {
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                transaction.execute(
                    "DELETE FROM account_logins WHERE service = ?1",
                    [format!("provider:{id}")],
                )?;
                transaction.execute("DELETE FROM login_providers WHERE id = ?1", [id])?;
                transaction.commit()
            })
            .await?;
        Ok(())
    }

    /// Reads the service's published settings and keys again; remembers
    /// the problem, if any, for the admin page.
    pub async fn check(&self, id: i64) -> Result<(), OidcError> {
        let Some(provider) = self.provider(id).await? else {
            return Ok(());
        };
        let result = match discover(&provider.issuer).await {
            Ok(discovery) => keys(&discovery).await.map(|_| ()),
            Err(error) => Err(error),
        };
        self.note_problem(id, result.as_ref().err()).await?;
        result
    }

    async fn note_problem(&self, id: i64, problem: Option<&OidcError>) -> Result<(), OidcError> {
        let text = problem.map(ToString::to_string);
        self.db
            .call(move |connection| {
                connection.execute(
                    "UPDATE login_providers SET last_problem = ?1 WHERE id = ?2",
                    rusqlite::params![text, id],
                )
            })
            .await?;
        Ok(())
    }

    /// Starts a sign-in (or, with `account_id`, adding the service to that
    /// account): remembers it for this browser and gives the address of the
    /// service's page. `back` is Bottleship's own address the service sends the
    /// browser back to (registered at the service).
    pub async fn start(
        &self,
        id: i64,
        account_id: Option<i64>,
        back: &str,
        now: i64,
    ) -> Result<Started, OidcError> {
        let provider = self
            .provider(id)
            .await?
            .ok_or(OidcError::NotOidc("it was removed"))?;
        let discovery = match discover(&provider.issuer).await {
            Ok(found) => found,
            Err(error) => {
                self.note_problem(id, Some(&error)).await?;
                return Err(error);
            }
        };
        let random = || new_token().map_err(|_| OidcError::Db("no random numbers".into()));
        let (browser_token, state, nonce, verifier) = (random()?, random()?, random()?, random()?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("response_type", "code")
            .append_pair("client_id", &provider.client_id)
            .append_pair("redirect_uri", back)
            .append_pair("scope", "openid profile email")
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .finish();
        let joiner = if discovery.authorization_endpoint.contains('?') {
            '&'
        } else {
            '?'
        };
        let go_to = format!("{}{joiner}{query}", discovery.authorization_endpoint);
        let hash = session_fingerprint(&browser_token);
        self.db
            .call(move |connection| {
                connection.execute(
                    "DELETE FROM login_waits WHERE made_at <= ?1",
                    [now - WAIT_SECONDS],
                )?;
                connection.execute(
                    "INSERT OR REPLACE INTO login_waits
                         (browser_hash, provider_id, state, nonce, verifier, account_id, made_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    rusqlite::params![hash, id, state, nonce, verifier, account_id, now],
                )
            })
            .await?;
        Ok(Started {
            browser_token,
            go_to,
        })
    }

    /// The service sent the browser back with `state` and `code` (or
    /// `error`). The waiting sign-in is used up whatever happens.
    pub async fn finish(
        &self,
        browser_token: &str,
        state: &str,
        code: Option<&str>,
        back: &str,
        now: i64,
    ) -> Result<Finished, FinishFailed> {
        let hash = session_fingerprint(browser_token);
        let waiting = self
            .db
            .call(move |connection| {
                let found = connection
                    .query_row(
                        "SELECT provider_id, state, nonce, verifier, account_id, made_at
                         FROM login_waits WHERE browser_hash = ?1",
                        [&hash],
                        |row| {
                            Ok((
                                row.get::<_, i64>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                                row.get::<_, String>(3)?,
                                row.get::<_, Option<i64>>(4)?,
                                row.get::<_, i64>(5)?,
                            ))
                        },
                    )
                    .optional()?;
                // Single use: gone as soon as it is read.
                connection.execute("DELETE FROM login_waits WHERE browser_hash = ?1", [&hash])?;
                Ok(found)
            })
            .await
            .map_err(|error| FinishFailed::Failed(error.into()))?;
        let Some((provider_id, expected_state, nonce, verifier, account_id, made_at)) = waiting
        else {
            return Err(FinishFailed::NothingWaiting);
        };
        if now - made_at >= WAIT_SECONDS
            || !bool::from(expected_state.as_bytes().ct_eq(state.as_bytes()))
        {
            return Err(FinishFailed::NothingWaiting);
        }
        let Some(code) = code else {
            return Err(FinishFailed::Declined);
        };
        let provider = self
            .provider(provider_id)
            .await
            .map_err(FinishFailed::Failed)?
            .ok_or(FinishFailed::NothingWaiting)?;
        let secret = self
            .secret(provider_id)
            .await
            .map_err(FinishFailed::Failed)?;
        let checked = async {
            let discovery = discover(&provider.issuer).await?;
            let token =
                exchange_code(&discovery, &provider, &secret, code, &verifier, back).await?;
            let jwks = keys(&discovery).await?;
            check_id_token(
                &token,
                &jwks,
                &discovery.issuer,
                &provider.client_id,
                &nonce,
            )
        }
        .await;
        let person = match checked {
            Ok(person) => person,
            Err(OidcError::Refused) => return Err(FinishFailed::Declined),
            Err(error) => {
                let _ = self.note_problem(provider_id, Some(&error)).await;
                return Err(FinishFailed::Failed(error));
            }
        };
        Ok(Finished {
            provider,
            account_id,
            person,
        })
    }

    async fn secret(&self, id: i64) -> Result<String, OidcError> {
        let found: Option<(Vec<u8>, String)> = self
            .db
            .read(move |connection| {
                connection
                    .query_row(
                        "SELECT sealed_secret, issuer FROM login_providers WHERE id = ?1",
                        [id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
            })
            .await?;
        let cannot =
            || OidcError::Db("the client secret can't be opened (another key file?)".into());
        let Some((sealed, issuer)) = found else {
            return Err(cannot());
        };
        let open = match self.sealer.open(&sealed, &issuer) {
            Some(open) => open,
            None => {
                // Sealed before #142, tied to no issuer: sealed again, tied
                // to its own, so it opens nowhere else from now on.
                let open = self.sealer.open_unbound(&sealed).ok_or_else(cannot)?;
                if let Ok(again) = self.sealer.seal(&open, &issuer) {
                    let _ = self
                        .db
                        .call(move |connection| {
                            connection.execute(
                                "UPDATE login_providers SET sealed_secret = ?1 WHERE id = ?2",
                                rusqlite::params![again, id],
                            )
                        })
                        .await;
                }
                open
            }
        };
        String::from_utf8(open).map_err(|_| cannot())
    }
}

/// Trades the code for tokens at the service, from the server.
async fn exchange_code(
    discovery: &Discovery,
    provider: &Provider,
    secret: &str,
    code: &str,
    verifier: &str,
    back: &str,
) -> Result<String, OidcError> {
    let place = Place::parse(&discovery.token_endpoint)?;
    // The spec's default is the client ID and secret in the Authorization
    // header; some services only take them in the form.
    let basic = discovery
        .token_endpoint_auth_methods_supported
        .as_ref()
        .is_none_or(|methods| methods.iter().any(|method| method == "client_secret_basic"));
    let mut headers = Vec::new();
    let form = {
        let mut form = form_urlencoded::Serializer::new(String::new());
        form.append_pair("grant_type", "authorization_code")
            .append_pair("code", code)
            .append_pair("redirect_uri", back)
            .append_pair("code_verifier", verifier)
            .append_pair("client_id", &provider.client_id);
        if basic {
            let encode =
                |text: &str| form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>();
            let pair = format!("{}:{}", encode(&provider.client_id), encode(secret));
            headers.push((AUTHORIZATION, format!("Basic {}", STANDARD.encode(pair))));
        } else {
            form.append_pair("client_secret", secret);
        }
        form.finish()
    };
    let (status, body) = ask(&place, Method::POST, &headers, Some(form)).await?;
    match status {
        200 => {}
        400 | 401 | 403 => return Err(OidcError::Refused),
        _ => return Err(OidcError::NotOidc("the token address gave an error")),
    }
    let answer: TokenAnswer =
        serde_json::from_str(&body).map_err(|_| OidcError::NotOidc("the token answer"))?;
    answer.id_token.ok_or(OidcError::NotOidc(
        "no ID token (is \"openid\" allowed for Bottleship?)",
    ))
}

/// Checks the ID token: signature with the service's keys, issuer,
/// audience, expiry (by the library), then the nonce and `azp`.
fn check_id_token(
    token: &str,
    jwks: &JwkSet,
    issuer: &str,
    client_id: &str,
    nonce: &str,
) -> Result<Person, OidcError> {
    let header =
        jsonwebtoken::decode_header(token).map_err(|_| OidcError::BadToken("unreadable".into()))?;
    if !ALGORITHMS.contains(&header.alg) {
        return Err(OidcError::BadToken(format!(
            "signed with {:?}, which Bottleship doesn't accept",
            header.alg
        )));
    }
    let candidates: Vec<_> = jwks
        .keys
        .iter()
        .filter(|key| {
            matches!(
                key.common.public_key_use,
                None | Some(PublicKeyUse::Signature)
            ) && match (&header.kid, &key.common.key_id) {
                (Some(wanted), Some(id)) => wanted == id,
                (Some(_), None) => false,
                (None, _) => true,
            }
        })
        .collect();
    let [key] = candidates.as_slice() else {
        return Err(OidcError::BadToken("no single matching signing key".into()));
    };
    if let Some(key_alg) = &key.common.key_algorithm
        && Algorithm::from_str(&key_alg.to_string()).ok() != Some(header.alg)
    {
        return Err(OidcError::BadToken(
            "signing key algorithm doesn't match the token".into(),
        ));
    }
    let decoding =
        DecodingKey::from_jwk(key).map_err(|_| OidcError::BadToken("an unusable key".into()))?;
    let mut validation = Validation::new(header.alg);
    validation.set_issuer(&[issuer]);
    validation.set_audience(&[client_id]);
    validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    validation.leeway = 60;
    let claims = jsonwebtoken::decode::<Claims>(token, &decoding, &validation)
        .map_err(|error| OidcError::BadToken(error.to_string()))?
        .claims;
    let nonce_ok = claims
        .nonce
        .as_deref()
        .is_some_and(|got| bool::from(got.as_bytes().ct_eq(nonce.as_bytes())));
    if !nonce_ok {
        return Err(OidcError::BadToken("the nonce doesn't match".into()));
    }
    if claims.azp.as_deref().is_some_and(|azp| azp != client_id) {
        return Err(OidcError::BadToken("made for another client".into()));
    }
    if claims.aud.multiple && claims.azp.is_none() {
        return Err(OidcError::BadToken(
            "made for several clients without naming this one".into(),
        ));
    }
    if claims.sub.is_empty() || claims.sub.len() > 255 {
        return Err(OidcError::BadToken("no usable subject".into()));
    }
    let verified = match &claims.email_verified {
        Some(serde_json::Value::Bool(yes)) => *yes,
        Some(serde_json::Value::String(text)) => text == "true",
        _ => false,
    };
    Ok(Person {
        subject: claims.sub,
        username: claims
            .preferred_username
            .filter(|name| !name.trim().is_empty()),
        confirmed_email: claims.email.filter(|_| verified),
    })
}
