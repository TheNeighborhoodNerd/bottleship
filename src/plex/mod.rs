//! Signing in with Plex and importing the people a Plex server is shared
//! with (roadmap step 18, f52 and f55).
//!
//! Plex checks the password on its own sign-in page, with a "PIN": Bottleship asks
//! plex.tv for a PIN, sends the browser to Plex's page to approve it, and
//! then asks plex.tv whether it was approved. Bottleship never sees a Plex
//! password. Everything goes through plex.tv, never to the Plex server
//! itself.
//!
//! The addresses Bottleship asks are fixed here (`plex.tv`), over https with the
//! system's trusted certificates. Nothing an admin or visitor types is ever
//! used as an address, so this can't be aimed at anything else (no SSRF).
//! Only tests point it at a local pretend plex.tv.
//!
//! An account from Plex is linked by the Plex user's **id**, never by name.

use std::fmt;
use std::sync::Arc;

use hyper::header::{ACCEPT, CONNECTION, HOST, HeaderName, HeaderValue, USER_AGENT};
use hyper::{Method, Uri};
use rusqlite::OptionalExtension;
use serde_json::Value;
use tokio::net::TcpStream;

use crate::auth::{PlexSealer, new_token, session_fingerprint};
use crate::db::{Db, DbError};
use crate::fetch::{self, MAX_ANSWER_BYTES, WAIT};

/// How long a PIN stays good: Plex's own are good for 15 minutes.
pub const PIN_SECONDS: i64 = 15 * 60;
/// The most of the friends list Bottleship reads (it can be long).
const MAX_FRIENDS_BYTES: usize = 4 * 1024 * 1024;
/// The most nodes in the friends list's XML.
const MAX_XML_NODES: u32 = 200_000;

/// What a PIN is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Someone signing in to Bottleship.
    SignIn,
    /// An admin connecting their Plex account.
    Connect,
    /// A signed-in person adding Plex to their account (step 19).
    Link,
}

impl Purpose {
    fn text(self) -> &'static str {
        match self {
            Self::SignIn => "sign_in",
            Self::Connect => "connect",
            Self::Link => "link",
        }
    }
}

/// A Plex user, as plex.tv describes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlexUser {
    /// Plex's own number for the user: what Bottleship links to.
    pub id: i64,
    pub username: String,
}

/// A Plex server an account can see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlexServer {
    /// Its `clientIdentifier`, the same in everyone's lists.
    pub id: String,
    pub name: String,
    /// The account owns it (rather than being shared it).
    pub owned: bool,
}

/// A PIN at plex.tv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub id: i64,
    /// The short code Plex's sign-in page asks for.
    pub code: String,
    /// The person's token, once they approved. Never kept.
    pub token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlexError {
    /// plex.tv didn't answer in time, or at all. Not a refusal.
    Unreachable(String),
    /// Something answered, but not like plex.tv.
    NotPlex,
    /// plex.tv refused the token (it is old, or was revoked).
    TokenRefused,
    /// plex.tv doesn't know this PIN any more.
    PinGone,
    /// Plex isn't connected yet (no owner token, or no server chosen).
    NotConnected,
    /// The server isn't one the connected account owns.
    NoSuchServer,
    /// A value that can't be sent safely (a control character in a token).
    BadValue,
    Db(String),
}

impl fmt::Display for PlexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(detail) => write!(f, "plex.tv didn't answer: {detail}"),
            Self::NotPlex => write!(f, "plex.tv answered, but not in the way Bottleship expects"),
            Self::TokenRefused => write!(f, "plex.tv refused the saved sign-in"),
            Self::PinGone => write!(f, "plex.tv no longer knows this sign-in"),
            Self::NotConnected => write!(f, "Plex isn't connected"),
            Self::NoSuchServer => write!(f, "that isn't a server this Plex account owns"),
            Self::BadValue => write!(f, "a value holds characters that can't be sent"),
            Self::Db(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for PlexError {}

impl From<DbError> for PlexError {
    fn from(error: DbError) -> Self {
        Self::Db(error.to_string())
    }
}

/// Says on the server what went wrong with Plex.
pub fn log_failure(error: &PlexError) {
    eprintln!("Bottleship Plex: {error}");
}

// ----- plex.tv ------------------------------------------------------------------------

/// Where plex.tv is. Only tests use anything but the real one.
#[derive(Debug, Clone)]
struct Base {
    tls: bool,
    host: String,
    port: u16,
}

impl Base {
    fn real() -> Self {
        Self {
            tls: true,
            host: "plex.tv".to_string(),
            port: 443,
        }
    }

    /// `http://127.0.0.1:1234`, for the pretend plex.tv in tests.
    fn plain(address: &str) -> Option<Self> {
        let rest = address.strip_prefix("http://")?;
        let (host, port) = rest.trim_end_matches('/').rsplit_once(':')?;
        Some(Self {
            tls: false,
            host: host.to_string(),
            port: port.parse().ok()?,
        })
    }

    fn host_header(&self) -> String {
        match (self.tls, self.port) {
            (true, 443) => self.host.clone(),
            _ => format!("{}:{}", self.host, self.port),
        }
    }
}

/// The TLS settings (shared with the other https callers, see
/// [`fetch::https_config`]).
fn tls_config() -> Result<Arc<rustls::ClientConfig>, PlexError> {
    fetch::https_config().map_err(PlexError::Unreachable)
}

/// What plex.tv said.
struct Answer {
    status: u16,
    body: String,
}

fn unreachable_error(error: &std::io::Error) -> PlexError {
    PlexError::Unreachable(error.kind().to_string())
}

#[derive(Clone)]
struct Client {
    base: Base,
}

impl Client {
    /// One request, with a time limit and a size cap. The answer is read
    /// whole, or refused.
    async fn call(
        &self,
        method: &str,
        path: &str,
        client_id: &str,
        token: Option<&str>,
        max: usize,
    ) -> Result<Answer, PlexError> {
        let request = self
            .build(method, path, client_id, token)
            .ok_or(PlexError::BadValue)?;
        let base = self.base.clone();
        let asked = async move {
            // Through the shared address check, like every other call out:
            // a place Bottleship never reads from is refused before connecting.
            let places = fetch::vet(&base.host, base.port)
                .await
                .map_err(|error| match error {
                    fetch::FetchError::NotAllowed => {
                        PlexError::Unreachable("that address is not allowed".to_string())
                    }
                    other => PlexError::Unreachable(other.to_string()),
                })?;
            let tcp = TcpStream::connect(&places[..])
                .await
                .map_err(|error| unreachable_error(&error))?;
            let answer = if base.tls {
                let name = rustls_pki_types::ServerName::try_from(base.host.clone())
                    .map_err(|_| PlexError::NotPlex)?;
                let connector = tokio_rustls::TlsConnector::from(tls_config()?);
                let stream = connector
                    .connect(name, tcp)
                    .await
                    .map_err(|error| PlexError::Unreachable(format!("TLS: {error}")))?;
                fetch::exchange(stream, request, max).await
            } else {
                fetch::exchange(tcp, request, max).await
            };
            let (status, body) = answer.map_err(|_| PlexError::NotPlex)?;
            // Cut off or too big: refused, never half-read.
            let body = body.ok_or(PlexError::NotPlex)?;
            Ok(Answer {
                status,
                body: String::from_utf8_lossy(&body).into_owned(),
            })
        };
        tokio::time::timeout(WAIT, asked)
            .await
            .map_err(|_| PlexError::Unreachable("no answer in time".to_string()))?
    }

    fn build(
        &self,
        method: &str,
        path: &str,
        client_id: &str,
        token: Option<&str>,
    ) -> Option<hyper::Request<http_body_util::Full<hyper::body::Bytes>>> {
        if !path.starts_with('/') {
            return None;
        }
        let target: Uri = path.parse().ok()?;
        let mut built = hyper::Request::builder()
            .method(Method::from_bytes(method.as_bytes()).ok()?)
            .uri(target)
            .header(HOST, HeaderValue::from_str(&self.base.host_header()).ok()?)
            .header(CONNECTION, "close")
            .header(ACCEPT, "application/json")
            .header(USER_AGENT, "Bottleship")
            .header(
                HeaderName::from_static("x-plex-client-identifier"),
                HeaderValue::from_str(client_id).ok()?,
            )
            .header(HeaderName::from_static("x-plex-product"), "Bottleship")
            .header(
                HeaderName::from_static("x-plex-version"),
                env!("CARGO_PKG_VERSION"),
            );
        if let Some(token) = token {
            built = built.header(
                HeaderName::from_static("x-plex-token"),
                HeaderValue::from_str(token).ok()?,
            );
        }
        built
            .body(http_body_util::Full::new(hyper::body::Bytes::new()))
            .ok()
    }

    async fn json(
        &self,
        method: &str,
        path: &str,
        client_id: &str,
        token: Option<&str>,
        gone: PlexError,
    ) -> Result<Value, PlexError> {
        let answer = self
            .call(method, path, client_id, token, MAX_ANSWER_BYTES)
            .await?;
        match answer.status {
            200 | 201 => {}
            401 | 403 => return Err(PlexError::TokenRefused),
            404 => return Err(gone),
            _ => return Err(PlexError::NotPlex),
        }
        serde_json::from_str(&answer.body).map_err(|_| PlexError::NotPlex)
    }

    async fn create_pin(&self, client_id: &str) -> Result<Pin, PlexError> {
        let value = self
            .json(
                "POST",
                "/api/v2/pins?strong=true",
                client_id,
                None,
                PlexError::NotPlex,
            )
            .await?;
        pin_from(&value).ok_or(PlexError::NotPlex)
    }

    async fn read_pin(&self, client_id: &str, id: i64) -> Result<Pin, PlexError> {
        let value = self
            .json(
                "GET",
                &format!("/api/v2/pins/{id}"),
                client_id,
                None,
                PlexError::PinGone,
            )
            .await?;
        pin_from(&value).ok_or(PlexError::NotPlex)
    }

    async fn user(&self, client_id: &str, token: &str) -> Result<PlexUser, PlexError> {
        let value = self
            .json(
                "GET",
                "/api/v2/user",
                client_id,
                Some(token),
                PlexError::NotPlex,
            )
            .await?;
        let id = value
            .get("id")
            .and_then(Value::as_i64)
            .ok_or(PlexError::NotPlex)?;
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
        };
        let username = text("username")
            .or_else(|| text("title"))
            .ok_or(PlexError::NotPlex)?;
        Ok(PlexUser {
            id,
            username: username.to_string(),
        })
    }

    /// The Plex servers this token's account owns or is shared.
    async fn servers(&self, client_id: &str, token: &str) -> Result<Vec<PlexServer>, PlexError> {
        let value = self
            .json(
                "GET",
                "/api/v2/resources",
                client_id,
                Some(token),
                PlexError::NotPlex,
            )
            .await?;
        let list = value.as_array().ok_or(PlexError::NotPlex)?;
        Ok(list
            .iter()
            .filter_map(|item| {
                let text = |key: &str| item.get(key).and_then(Value::as_str);
                let provides = text("provides")?;
                if !provides.split(',').any(|part| part.trim() == "server") {
                    return None;
                }
                let id = text("clientIdentifier").filter(|id| !id.is_empty())?;
                Some(PlexServer {
                    id: id.to_string(),
                    name: text("name").unwrap_or("Plex server").to_string(),
                    owned: item.get("owned").and_then(Value::as_bool).unwrap_or(false),
                })
            })
            .collect())
    }

    /// The people `token`'s account has shared the server `server_id` with.
    /// plex.tv only gives this list as XML.
    async fn shared_with(
        &self,
        client_id: &str,
        token: &str,
        server_id: &str,
    ) -> Result<Vec<PlexUser>, PlexError> {
        let answer = self
            .call(
                "GET",
                "/api/users",
                client_id,
                Some(token),
                MAX_FRIENDS_BYTES,
            )
            .await?;
        match answer.status {
            200 => {}
            401 | 403 => return Err(PlexError::TokenRefused),
            _ => return Err(PlexError::NotPlex),
        }
        shared_from_xml(&answer.body, server_id).ok_or(PlexError::NotPlex)
    }
}

fn pin_from(value: &Value) -> Option<Pin> {
    let id = value.get("id").and_then(Value::as_i64)?;
    let code = value.get("code").and_then(Value::as_str)?;
    if code.is_empty() || !code.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let token = value
        .get("authToken")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(str::to_string);
    Some(Pin {
        id,
        code: code.to_string(),
        token,
    })
}

/// Reads plex.tv's friends list (XML): everyone with a `Server` of
/// `server_id` that they have accepted. `None` if it isn't that XML.
fn shared_from_xml(xml: &str, server_id: &str) -> Option<Vec<PlexUser>> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        ..roxmltree::ParsingOptions::default()
    };
    let document = roxmltree::Document::parse_with_options(xml, options).ok()?;
    let root = document.root_element();
    if root.tag_name().name() != "MediaContainer" {
        return None;
    }
    let mut people = Vec::new();
    for user in root.children().filter(|node| node.has_tag_name("User")) {
        let id: i64 = user.attribute("id")?.parse().ok()?;
        // A managed (Plex Home) user has no username, and no Plex login of
        // their own: not someone who can sign in.
        let Some(name) = user
            .attribute("username")
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let shared = user
            .children()
            .filter(|node| node.has_tag_name("Server"))
            .any(|server| {
                server.attribute("machineIdentifier") == Some(server_id)
                    && server.attribute("pending") != Some("1")
            });
        if shared {
            people.push(PlexUser {
                id,
                username: name.to_string(),
            });
        }
    }
    Some(people)
}

/// The sign-in page on plex.tv for a PIN: it names the app ("Bottleship") and
/// asks the person to approve it, then sends the browser to `forward_to`.
pub fn sign_in_link(client_id: &str, code: &str, forward_to: &str) -> String {
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
    format!(
        "https://app.plex.tv/auth#?clientID={}&code={}&forwardUrl={}&context%5Bdevice%5D%5Bproduct%5D=Bottleship",
        utf8_percent_encode(client_id, NON_ALPHANUMERIC),
        utf8_percent_encode(code, NON_ALPHANUMERIC),
        utf8_percent_encode(forward_to, NON_ALPHANUMERIC),
    )
}

// ----- Bottleship's side --------------------------------------------------------------------

/// The Plex server people must be shared with, as saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub id: String,
    pub name: String,
}

/// What an admin sees about the connection.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    /// An owner token is saved (never shown).
    pub has_token: bool,
    pub server: Option<Chosen>,
}

/// A PIN that is waiting for approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub pin_id: i64,
    pub code: String,
    pub made_at: i64,
    /// The admin it was made for (for connecting).
    pub account_id: Option<i64>,
}

/// A PIN just made: the cookie value for the browser, and what the browser
/// needs to go to Plex's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub browser_token: String,
    pub code: String,
    pub client_id: String,
}

/// Bottleship's Plex connection: the sealed owner token, the chosen server, and
/// the PINs waiting for approval.
#[derive(Clone)]
pub struct Plex {
    db: Db,
    sealer: PlexSealer,
    client: Client,
}

impl fmt::Debug for Plex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Plex")
    }
}

impl Plex {
    pub fn new(db: Db, sealer: PlexSealer) -> Self {
        Self {
            db,
            sealer,
            client: Client { base: Base::real() },
        }
    }

    /// Like [`Plex::new`], but asking a pretend plex.tv at
    /// `http://127.0.0.1:<port>`. Only for tests.
    #[doc(hidden)]
    pub fn for_tests(db: Db, sealer: PlexSealer, pretend: &str) -> Option<Self> {
        Some(Self {
            db,
            sealer,
            client: Client {
                base: Base::plain(pretend)?,
            },
        })
    }

    /// This Bottleship's random name for itself at plex.tv, made the first time.
    pub async fn client_id(&self) -> Result<String, PlexError> {
        let existing: Option<String> = self
            .db
            .read(|connection| {
                connection
                    .query_row(
                        "SELECT client_id FROM plex_settings WHERE id = 1",
                        [],
                        |row| row.get(0),
                    )
                    .optional()
            })
            .await?;
        if let Some(id) = existing {
            return Ok(id);
        }
        let fresh = new_token().map_err(|_| PlexError::Db("no random numbers".into()))?;
        let fresh: String = fresh.chars().take(32).collect();
        Ok(self
            .db
            .call(move |connection| {
                connection.execute(
                    "INSERT OR IGNORE INTO plex_settings (id, client_id) VALUES (1, ?1)",
                    [&fresh],
                )?;
                connection.query_row(
                    "SELECT client_id FROM plex_settings WHERE id = 1",
                    [],
                    |row| row.get(0),
                )
            })
            .await?)
    }

    pub async fn status(&self) -> Result<Status, PlexError> {
        Ok(self
            .db
            .read(|connection| {
                Ok(connection
                    .query_row(
                        "SELECT sealed_owner_token IS NOT NULL, server_id, server_name
                         FROM plex_settings WHERE id = 1",
                        [],
                        |row| {
                            let server: Option<String> = row.get(1)?;
                            let name: Option<String> = row.get(2)?;
                            Ok(Status {
                                has_token: row.get(0)?,
                                server: server.map(|id| Chosen {
                                    id,
                                    name: name.unwrap_or_default(),
                                }),
                            })
                        },
                    )
                    .optional()?
                    .unwrap_or_default())
            })
            .await?)
    }

    /// Plex is ready for sign-ins: an owner token and a chosen server.
    pub async fn is_connected(&self) -> bool {
        matches!(
            self.status().await,
            Ok(Status {
                has_token: true,
                server: Some(_)
            })
        )
    }

    /// The server people must be shared with, if one is chosen.
    pub async fn chosen_server(&self) -> Result<Option<Chosen>, PlexError> {
        Ok(self.status().await?.server)
    }

    async fn owner_token(&self) -> Result<String, PlexError> {
        let sealed: Option<Vec<u8>> = self
            .db
            .read(|connection| {
                Ok(connection
                    .query_row(
                        "SELECT sealed_owner_token FROM plex_settings WHERE id = 1",
                        [],
                        |row| row.get(0),
                    )
                    .optional()?
                    .flatten())
            })
            .await?;
        sealed
            .and_then(|sealed| self.sealer.open(&sealed))
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or(PlexError::NotConnected)
    }

    /// Keeps the owner's token (sealed). A different Plex account than
    /// before forgets the chosen server: it may not be theirs.
    pub async fn save_owner_token(&self, token: &str) -> Result<(), PlexError> {
        self.client_id().await?;
        let sealed = self
            .sealer
            .seal(token.as_bytes())
            .map_err(|_| PlexError::Db("the random number source failed".into()))?;
        self.db
            .call(move |connection| {
                connection.execute(
                    "UPDATE plex_settings
                     SET sealed_owner_token = ?1, server_id = NULL, server_name = NULL,
                         last_problem = NULL
                     WHERE id = 1",
                    [sealed],
                )
            })
            .await?;
        Ok(())
    }

    /// The servers the connected account owns, to choose from.
    pub async fn owned_servers(&self) -> Result<Vec<PlexServer>, PlexError> {
        let token = self.owner_token().await?;
        let client_id = self.client_id().await?;
        let mut servers = self.client.servers(&client_id, &token).await?;
        servers.retain(|server| server.owned);
        Ok(servers)
    }

    /// Chooses the server by its id, which must be one the connected
    /// account owns right now (the id typed is only ever compared with
    /// plex.tv's own list).
    pub async fn choose_server(&self, id: &str) -> Result<Chosen, PlexError> {
        let found = self
            .owned_servers()
            .await?
            .into_iter()
            .find(|server| server.id == id)
            .ok_or(PlexError::NoSuchServer)?;
        let chosen = Chosen {
            id: found.id,
            name: found.name,
        };
        let saved = chosen.clone();
        self.db
            .call(move |connection| {
                connection.execute(
                    "UPDATE plex_settings SET server_id = ?1, server_name = ?2, last_problem = NULL
                     WHERE id = 1",
                    [&saved.id, &saved.name],
                )
            })
            .await?;
        Ok(chosen)
    }

    /// Asks plex.tv whether the saved owner token still works and the
    /// chosen server is still the account's.
    pub async fn check(&self) -> Result<(PlexUser, Chosen), PlexError> {
        let token = self.owner_token().await?;
        let client_id = self.client_id().await?;
        let user = self.client.user(&client_id, &token).await?;
        let chosen = self.chosen_server().await?.ok_or(PlexError::NotConnected)?;
        let servers = self.client.servers(&client_id, &token).await?;
        if !servers.iter().any(|s| s.owned && s.id == chosen.id) {
            return Err(PlexError::NoSuchServer);
        }
        Ok((user, chosen))
    }

    /// Everyone the chosen server is shared with, for importing.
    pub async fn shared_people(&self) -> Result<Vec<PlexUser>, PlexError> {
        let token = self.owner_token().await?;
        let client_id = self.client_id().await?;
        let chosen = self.chosen_server().await?.ok_or(PlexError::NotConnected)?;
        self.client
            .shared_with(&client_id, &token, &chosen.id)
            .await
    }

    /// Disconnects Plex: the token and the chosen server are thrown away.
    /// Accounts from Plex stay, but can't sign in until it is connected
    /// again. Waiting PINs are dropped.
    pub async fn forget(&self) -> Result<(), PlexError> {
        self.db
            .call(|connection| {
                connection.execute(
                    "UPDATE plex_settings
                     SET sealed_owner_token = NULL, server_id = NULL, server_name = NULL,
                         last_problem = NULL",
                    [],
                )?;
                connection.execute("DELETE FROM plex_pins", [])
            })
            .await?;
        Ok(())
    }

    // ----- PINs -----

    /// Makes a PIN at plex.tv and remembers it for this browser. The
    /// returned `browser_token` goes in the browser's cookie; only its
    /// fingerprint is kept here.
    pub async fn start_pin(
        &self,
        purpose: Purpose,
        account_id: Option<i64>,
        now: i64,
    ) -> Result<Started, PlexError> {
        let client_id = self.client_id().await?;
        let pin = self.client.create_pin(&client_id).await?;
        let browser_token = new_token().map_err(|_| PlexError::Db("no random numbers".into()))?;
        let (hash, code, pin_id) = (
            session_fingerprint(&browser_token),
            pin.code.clone(),
            pin.id,
        );
        self.db
            .call(move |connection| {
                connection.execute(
                    "DELETE FROM plex_pins WHERE made_at <= ?1",
                    [now - PIN_SECONDS],
                )?;
                connection.execute(
                    "INSERT OR REPLACE INTO plex_pins
                         (browser_hash, pin_id, code, purpose, account_id, made_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    rusqlite::params![hash, pin_id, code, purpose.text(), account_id, now],
                )
            })
            .await?;
        Ok(Started {
            browser_token,
            code: pin.code,
            client_id,
        })
    }

    /// The PIN this browser is waiting on, if it is still good and was made
    /// for this purpose (and, for connecting, for this admin).
    pub async fn waiting(
        &self,
        browser_token: &str,
        purpose: Purpose,
        now: i64,
    ) -> Result<Option<Waiting>, PlexError> {
        let hash = session_fingerprint(browser_token);
        Ok(self
            .db
            .read(move |connection| {
                let found = connection
                    .query_row(
                        "SELECT pin_id, code, made_at, account_id FROM plex_pins
                         WHERE browser_hash = ?1 AND purpose = ?2",
                        rusqlite::params![hash, purpose.text()],
                        |row| {
                            Ok(Waiting {
                                pin_id: row.get(0)?,
                                code: row.get(1)?,
                                made_at: row.get(2)?,
                                account_id: row.get(3)?,
                            })
                        },
                    )
                    .optional()?;
                Ok(found.filter(|waiting| now - waiting.made_at < PIN_SECONDS))
            })
            .await?)
    }

    /// Throws this browser's waiting PIN away (used, refused, or out of
    /// time). True if this call threw it away: of two requests finishing the
    /// same PIN at once, only one gets true and may go on (#134).
    pub async fn drop_pin(&self, browser_token: &str) -> Result<bool, PlexError> {
        let hash = session_fingerprint(browser_token);
        let dropped = self
            .db
            .call(move |connection| {
                connection.execute("DELETE FROM plex_pins WHERE browser_hash = ?1", [hash])
            })
            .await?;
        Ok(dropped > 0)
    }

    /// Asks plex.tv whether the waiting PIN was approved: the person's
    /// token if so, `None` if not yet.
    pub async fn approved_token(&self, waiting: &Waiting) -> Result<Option<String>, PlexError> {
        let client_id = self.client_id().await?;
        match self.client.read_pin(&client_id, waiting.pin_id).await {
            Ok(pin) => Ok(pin.token),
            Err(PlexError::PinGone) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Who the token belongs to.
    pub async fn who(&self, token: &str) -> Result<PlexUser, PlexError> {
        let client_id = self.client_id().await?;
        self.client.user(&client_id, token).await
    }

    /// Whether this person (by their own token) can see the chosen server:
    /// they own it or it is shared with them.
    pub async fn can_use_server(&self, token: &str, server_id: &str) -> Result<bool, PlexError> {
        let client_id = self.client_id().await?;
        let servers = self.client.servers(&client_id, token).await?;
        Ok(servers.iter().any(|server| server.id == server_id))
    }
}

#[cfg(test)]
mod tests;
