//! Sending email (f14, roadmap step 16), through a mail service the owner
//! connects. Email is optional everywhere: with no mail service set up, Bottleship
//! works as before (2026-11-15).
//!
//! Messages are built and sent with `lettre`, over encrypted connections
//! only (E8: STARTTLS or TLS, never plain), checked against the system's
//! list of trusted certificates (E9), or, when an admin chose "Trust this
//! server's own certificate" (Proton Mail Bridge, a server of your own),
//! against the one certificate they trusted: Bottleship checks it on each
//! connection before the password is sent. The mail password is sealed with
//! the key file. Sending goes through [`Sender`], so tests use [`Mailbox`]
//! instead of a real mail service.

mod presets;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lettre::Address;
use lettre::message::Mailbox as Recipient;
use lettre::message::header::ContentType;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{AsyncSmtpConnection, TlsParameters};
use lettre::transport::smtp::extension::ClientId;
use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};

pub use presets::{PRESETS, Preset, preset};

use crate::auth::MailSealer;
use crate::db::{Db, DbError};

/// How long Bottleship waits for the mail service before giving up.
const TIMEOUT: Duration = Duration::from_secs(15);

/// The kind of encrypted connection (E8: there is no plain one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// Starts plain and switches to encrypted before anything is sent
    /// (usually port 587).
    StartTls,
    /// Encrypted from the start (usually port 465).
    Tls,
}

impl Security {
    pub fn key(self) -> &'static str {
        match self {
            Self::StartTls => "starttls",
            Self::Tls => "tls",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "starttls" => Some(Self::StartTls),
            "tls" => Some(Self::Tls),
            _ => None,
        }
    }
}

/// The mail service's settings, as the Mail page shows them. The password
/// is not here: it stays sealed in the database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailSettings {
    pub preset: String,
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: String,
    /// The address mail comes from.
    pub from_address: String,
    /// The name shown with it, like "Sam's Bottleship".
    pub from_name: String,
    /// Bottleship's own address for links in emails at home (`bottleship.lan:8585`).
    /// Online, links use the domain from the Caddy page instead.
    pub link_address: String,
    /// The fingerprint (SHA-256) of the server's own certificate, when an
    /// admin chose to trust it instead of the system's list.
    pub trusted_certificate: Option<Vec<u8>>,
    /// What went wrong the last time Bottleship tried to send, if it failed.
    pub last_problem: Option<String>,
    pub last_sent_at: Option<i64>,
}

/// Why a message couldn't be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MailRefused {
    NotAnAddress,
}

/// Why a message wasn't sent. Its words are safe to show an admin: they
/// never hold the mail password.
#[derive(Debug)]
pub enum MailError {
    /// No mail service is set up.
    NotSetUp,
    /// The stored password doesn't open with this key file.
    PasswordUnreadable,
    /// The "from" address in the settings isn't an address.
    BadFromAddress,
    /// The server, port, encryption or username changed, and no password
    /// was given: the saved one only goes where it was typed for.
    PasswordNeeded,
    /// The mail service said no, or couldn't be reached.
    Service(String),
    /// The server showed a certificate other than the one an admin trusted.
    /// Nothing was sent, and the password wasn't either.
    CertificateChanged,
    Random,
    Db(DbError),
}

impl fmt::Display for MailError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotSetUp => write!(f, "no mail service is set up"),
            Self::PasswordUnreadable => write!(
                f,
                "the saved mail password can't be opened with this key file; type it again"
            ),
            Self::BadFromAddress => write!(f, "the \"from\" address is not an email address"),
            Self::PasswordNeeded => write!(
                f,
                "the server or username changed, so the mail password must be typed again"
            ),
            Self::Service(said) => write!(f, "the mail service: {said}"),
            Self::CertificateChanged => write!(
                f,
                "the mail server showed a different certificate from the one that was trusted, so nothing was sent. If that is expected (the server or Proton Mail Bridge was set up again), save the Mail settings again to trust the new one"
            ),
            Self::Random => write!(f, "the system's random number source is not working"),
            Self::Db(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for MailError {}

impl From<DbError> for MailError {
    fn from(error: DbError) -> Self {
        Self::Db(error)
    }
}

/// For a mail change that was made but couldn't be written to the activity
/// log: said on the server, since the change itself worked.
pub fn log_not_logged(error: &crate::auth::AuthError) {
    eprintln!("Bottleship could not write a mail change to the activity log: {error}");
}

/// A link wasn't emailed because Bottleship doesn't know its own address yet.
pub fn log_no_address() {
    eprintln!(
        "Bottleship mail: no link sent, because Bottleship doesn't know its own address yet. An admin opening the admin home (or setting the domain on the Caddy page) fixes this."
    );
}

/// An invite email couldn't be put together (a bad address or subject).
pub fn log_invite_not_made(error: &MailRefused) {
    eprintln!("Bottleship mail: the invite message could not be made: {error:?}");
}

/// The hourly count of invite emails couldn't be read or written.
pub fn log_invite_not_counted(error: &crate::auth::AuthError) {
    eprintln!("Bottleship could not count an invite email against the hourly limit: {error}");
}

/// Says on the server that a message wasn't sent.
pub fn log_failure(error: &MailError) {
    eprintln!("Bottleship mail: {error}");
}

/// Line breaks and other control characters out of a header's text, so
/// nothing typed (a username, a site name) can add a header of its own.
pub(crate) fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// A plain-text message to one person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    to: Address,
    subject: String,
    body: String,
}

impl Message {
    /// `to` must be exactly one address.
    pub fn new(to: &str, subject: &str, body: &str) -> Result<Self, MailRefused> {
        let to = parse_address(to).ok_or(MailRefused::NotAnAddress)?;
        Ok(Self {
            to,
            subject: one_line(subject),
            body: body.to_string(),
        })
    }

    /// Who it goes to.
    pub fn to(&self) -> String {
        self.to.to_string()
    }

    fn build(&self, settings: &MailSettings) -> Result<lettre::Message, MailError> {
        let from = parse_address(&settings.from_address).ok_or(MailError::BadFromAddress)?;
        let name = one_line(&settings.from_name);
        let from = Recipient::new((!name.is_empty()).then_some(name), from);
        lettre::Message::builder()
            .from(from)
            .to(Recipient::new(None, self.to.clone()))
            .subject(self.subject.clone())
            .header(ContentType::TEXT_PLAIN)
            .body(self.body.clone())
            .map_err(|error| MailError::Service(error.to_string()))
    }

    /// The whole message as it would be sent, for tests and checks.
    pub fn formatted(&self, settings: &MailSettings) -> Result<String, MailError> {
        let built = self.build(settings)?;
        Ok(String::from_utf8_lossy(&built.formatted()).into_owned())
    }
}

/// One address, and nothing else (no "name <address>", no lists).
pub fn parse_address(text: &str) -> Option<Address> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    text.parse::<Address>().ok()
}

/// Where and how to reach the mail service, for one send.
#[derive(Clone, PartialEq, Eq)]
pub struct Connection {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: String,
    pub password: String,
    /// The only certificate fingerprint accepted, if the admin chose to
    /// trust the server's own certificate.
    pub trusted_certificate: Option<Vec<u8>>,
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("security", &self.security)
            .field("username", &self.username)
            .field("password", &"(hidden)")
            .field(
                "trusted_certificate",
                &self.trusted_certificate.as_deref().map(fingerprint_text),
            )
            .finish()
    }
}

/// A send under way.
pub type Sending<'a> = Pin<Box<dyn Future<Output = Result<(), MailError>> + Send + 'a>>;

/// A look at a server's certificate under way: its fingerprint.
pub type Looking<'a> = Pin<Box<dyn Future<Output = Result<Vec<u8>, MailError>> + Send + 'a>>;

/// What actually sends: [`SmtpSender`] for real, [`Mailbox`] in tests.
pub trait Sender: Send + Sync {
    /// Sends `messages` over one connection.
    fn send(&self, connection: Connection, messages: Vec<lettre::Message>) -> Sending<'_>;

    /// Connects (without signing in) and gives the fingerprint of the
    /// certificate the server shows, for "Trust this server's own
    /// certificate".
    fn look_at_certificate(&self, host: String, port: u16, security: Security) -> Looking<'_>;
}

/// A certificate's fingerprint as people compare them: `AB:CD:…`.
pub fn fingerprint_text(fingerprint: &[u8]) -> String {
    fingerprint
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Sends through a real mail service.
#[derive(Debug, Default)]
pub struct SmtpSender;

fn service(error: lettre::transport::smtp::Error) -> MailError {
    MailError::Service(error.to_string())
}

/// Opens an encrypted connection (STARTTLS or TLS, never plain), and
/// checks the certificate: against the system's list, or, with `trusted`,
/// that it is exactly the trusted one. Nothing secret has been sent yet.
async fn open(
    host: &str,
    port: u16,
    security: Security,
    trusted: Option<&[u8]>,
    accept_any: bool,
) -> Result<AsyncSmtpConnection, MailError> {
    let builder = TlsParameters::builder(host.to_string());
    // With a trusted certificate (or only looking at one), the system's
    // list and the name don't matter: the fingerprint is checked below,
    // and TLS itself still proves the server holds that certificate's key.
    let builder = if trusted.is_some() || accept_any {
        builder
            .dangerous_accept_invalid_certs(true)
            .dangerous_accept_invalid_hostnames(true)
    } else {
        builder
    };
    let tls = builder.build_rustls().map_err(service)?;
    let hello = ClientId::default();
    // The same check as every other address Bottleship asks (#129): never the
    // cloud metadata address, Caddy's admin or Bottleship's own port. The
    // addresses checked are the ones connected to, so the name can't change
    // its answer in between; the name still goes to TLS for the certificate.
    let places = crate::fetch::vet(host, port)
        .await
        .map_err(|refused| MailError::Service(refused.to_string()))?;
    let mut connection = None;
    let mut last_problem = None;
    for place in places {
        let tried = match security {
            Security::Tls => {
                AsyncSmtpConnection::connect_tokio1(
                    place,
                    Some(TIMEOUT),
                    &hello,
                    Some(tls.clone()),
                    None,
                )
                .await
            }
            Security::StartTls => {
                AsyncSmtpConnection::connect_tokio1(place, Some(TIMEOUT), &hello, None, None).await
            }
        };
        match tried {
            Ok(opened) => {
                connection = Some(opened);
                break;
            }
            Err(error) => last_problem = Some(error),
        }
    }
    let Some(mut connection) = connection else {
        return Err(
            last_problem.map_or_else(|| MailError::Service("no address".to_string()), service)
        );
    };
    if security == Security::StartTls {
        // Fails if the server can't switch to encrypted (E8).
        connection.starttls(tls, &hello).await.map_err(service)?;
    }
    if !connection.is_encrypted() {
        connection.abort().await;
        return Err(MailError::Service(
            "the connection is not encrypted".to_string(),
        ));
    }
    if let Some(trusted) = trusted {
        let shown = connection.peer_certificate().map_err(service)?;
        if Sha256::digest(&shown).as_slice() != trusted {
            connection.abort().await;
            return Err(MailError::CertificateChanged);
        }
    }
    Ok(connection)
}

/// The longest one send (connecting, signing in and every message) takes.
const WHOLE_SEND: Duration = Duration::from_secs(60);

impl Sender for SmtpSender {
    fn send(&self, connection: Connection, messages: Vec<lettre::Message>) -> Sending<'_> {
        Box::pin(async move {
            let work = async {
                let mut smtp = open(
                    &connection.host,
                    connection.port,
                    connection.security,
                    connection.trusted_certificate.as_deref(),
                    false,
                )
                .await?;
                let credentials = Credentials::new(connection.username, connection.password);
                smtp.auth(&[Mechanism::Plain, Mechanism::Login], &credentials)
                    .await
                    .map_err(service)?;
                for message in messages {
                    smtp.send(message.envelope(), &message.formatted())
                        .await
                        .map_err(service)?;
                }
                // The messages are sent; a failed goodbye changes nothing.
                let _ = smtp.quit().await;
                Ok(())
            };
            tokio::time::timeout(WHOLE_SEND, work)
                .await
                .unwrap_or_else(|_| Err(MailError::Service("timed out".to_string())))
        })
    }

    fn look_at_certificate(&self, host: String, port: u16, security: Security) -> Looking<'_> {
        Box::pin(async move {
            let work = async {
                let mut smtp = open(&host, port, security, None, true).await?;
                let shown = smtp.peer_certificate().map_err(service)?;
                let _ = smtp.quit().await;
                Ok(Sha256::digest(&shown).to_vec())
            };
            tokio::time::timeout(WHOLE_SEND, work)
                .await
                .unwrap_or_else(|_| Err(MailError::Service("timed out".to_string())))
        })
    }
}

/// One message a [`Mailbox`] was given.
#[derive(Debug, Clone)]
pub struct Sent {
    pub connection: Connection,
    /// The whole message, as it would have gone out.
    pub text: String,
}

/// Keeps what it is given instead of sending it. For tests, which read the
/// links out of the messages.
#[derive(Debug, Default)]
pub struct Mailbox {
    sent: Mutex<Vec<Sent>>,
    /// When set, every send fails with these words.
    failing: Mutex<Option<String>>,
    /// How many times it was asked to send (one connection each).
    connections: Mutex<usize>,
    /// The certificate fingerprint its pretend server shows.
    certificate: Mutex<Vec<u8>>,
}

impl Mailbox {
    /// A mailbox whose every send fails, as a mail service that refuses the
    /// login would.
    pub fn failing(said: &str) -> Self {
        let mailbox = Self::default();
        mailbox.set_failing(Some(said));
        mailbox
    }

    /// The fingerprint the pretend server shows from now on.
    pub fn set_certificate(&self, fingerprint: &[u8]) {
        *self
            .certificate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = fingerprint.to_vec();
    }

    /// How many connections were made to send.
    pub fn connections(&self) -> usize {
        *self
            .connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Makes every later send fail with `said` (or work again with `None`).
    pub fn set_failing(&self, said: Option<&str>) {
        *self
            .failing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = said.map(str::to_string);
    }

    pub fn sent(&self) -> Vec<Sent> {
        self.sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl Mailbox {
    fn shown_certificate(&self) -> Vec<u8> {
        let certificate = self
            .certificate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if certificate.is_empty() {
            vec![7; 32]
        } else {
            certificate
        }
    }
}

impl Sender for Mailbox {
    fn send(&self, connection: Connection, messages: Vec<lettre::Message>) -> Sending<'_> {
        Box::pin(async move {
            *self
                .connections
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
            let failing = self
                .failing
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            if let Some(said) = failing {
                return Err(MailError::Service(said));
            }
            if let Some(trusted) = &connection.trusted_certificate
                && *trusted != self.shown_certificate()
            {
                return Err(MailError::CertificateChanged);
            }
            let mut sent = self
                .sent
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for message in messages {
                let text = String::from_utf8_lossy(&message.formatted()).into_owned();
                sent.push(Sent {
                    connection: connection.clone(),
                    text,
                });
            }
            Ok(())
        })
    }

    fn look_at_certificate(&self, _host: String, _port: u16, _security: Security) -> Looking<'_> {
        Box::pin(async move {
            let failing = self
                .failing
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            match failing {
                Some(said) => Err(MailError::Service(said)),
                None => Ok(self.shown_certificate()),
            }
        })
    }
}

/// Bottleship's mail: its settings, and sending.
#[derive(Clone)]
pub struct Mail {
    db: Db,
    sealer: MailSealer,
    sender: Arc<dyn Sender>,
}

impl fmt::Debug for Mail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Mail")
    }
}

impl Mail {
    pub fn new(db: Db, sealer: MailSealer, sender: Arc<dyn Sender>) -> Self {
        Self { db, sealer, sender }
    }

    /// The settings, or `None` before mail is set up.
    pub async fn settings(&self) -> Result<Option<MailSettings>, MailError> {
        Ok(self.load().await?.map(|(settings, _)| settings))
    }

    pub async fn is_set_up(&self) -> Result<bool, MailError> {
        Ok(self
            .db
            .read(|connection| {
                connection.query_row(
                    "SELECT EXISTS (SELECT 1 FROM mail_settings WHERE id = 1)",
                    [],
                    |row| row.get(0),
                )
            })
            .await?)
    }

    /// The fingerprint of the certificate the server shows now, for an
    /// admin choosing to trust it. Nothing secret is sent.
    pub async fn look_at_certificate(
        &self,
        host: &str,
        port: u16,
        security: Security,
    ) -> Result<Vec<u8>, MailError> {
        self.sender
            .look_at_certificate(host.to_string(), port, security)
            .await
    }

    async fn load(&self) -> Result<Option<(MailSettings, Vec<u8>)>, MailError> {
        let found = self
            .db
            .read(|connection| {
                connection
                    .query_row(
                        "SELECT preset, host, port, security, username, from_address, from_name,
                                last_problem, last_sent_at, sealed_password, link_address,
                                pinned_certificate
                         FROM mail_settings WHERE id = 1",
                        [],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, i64>(2)?,
                                row.get::<_, String>(3)?,
                                row.get::<_, String>(4)?,
                                row.get::<_, String>(5)?,
                                row.get::<_, String>(6)?,
                                row.get::<_, Option<String>>(7)?,
                                row.get::<_, Option<i64>>(8)?,
                                row.get::<_, Vec<u8>>(9)?,
                                row.get::<_, String>(10)?,
                                row.get::<_, Option<Vec<u8>>>(11)?,
                            ))
                        },
                    )
                    .optional()
            })
            .await?;
        Ok(found.map(
            |(
                preset,
                host,
                port,
                security,
                username,
                from_address,
                from_name,
                problem,
                sent,
                sealed,
                link_address,
                trusted_certificate,
            )| {
                (
                    MailSettings {
                        preset,
                        host,
                        port: u16::try_from(port).unwrap_or(587),
                        security: Security::from_key(&security).unwrap_or(Security::StartTls),
                        username,
                        from_address,
                        from_name,
                        link_address,
                        trusted_certificate,
                        last_problem: problem,
                        last_sent_at: sent,
                    },
                    sealed,
                )
            },
        ))
    }

    /// Saves the settings. `password: None` keeps the one already stored
    /// (the Mail page never shows it again); the first save needs one.
    pub async fn save(
        &self,
        settings: MailSettings,
        password: Option<String>,
    ) -> Result<(), MailError> {
        let sealed = match password {
            Some(password) => Some(
                self.sealer
                    .seal(password.as_bytes())
                    .map_err(|_| MailError::Random)?,
            ),
            None => None,
        };
        let changed = self
            .db
            .call(move |connection| {
                // The saved password is kept only for the same server and
                // username it was typed for: it must never be sent to a new
                // server nobody typed it for.
                let keep: Option<Vec<u8>> = connection
                    .query_row(
                        "SELECT sealed_password FROM mail_settings
                         WHERE id = 1 AND host = ?1 AND port = ?2 AND security = ?3
                           AND username = ?4",
                        rusqlite::params![
                            settings.host.trim(),
                            i64::from(settings.port),
                            settings.security.key(),
                            settings.username.trim(),
                        ],
                        |row| row.get(0),
                    )
                    .optional()?;
                let Some(sealed) = sealed.or(keep) else {
                    return Ok(false);
                };
                connection.execute(
                    "INSERT OR REPLACE INTO mail_settings
                         (id, preset, host, port, security, username, sealed_password,
                          from_address, from_name, link_address, pinned_certificate,
                          last_problem, last_sent_at)
                     VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, NULL)",
                    rusqlite::params![
                        settings.preset,
                        settings.host.trim(),
                        i64::from(settings.port),
                        settings.security.key(),
                        settings.username.trim(),
                        sealed,
                        settings.from_address.trim(),
                        settings.from_name.trim(),
                        settings.link_address.trim(),
                        settings.trusted_certificate,
                    ],
                )?;
                Ok(true)
            })
            .await?;
        if changed {
            Ok(())
        } else {
            Err(MailError::PasswordNeeded)
        }
    }

    /// Removes the mail service: settings and password.
    pub async fn forget(&self) -> Result<(), MailError> {
        self.db
            .call(|connection| connection.execute("DELETE FROM mail_settings", []))
            .await?;
        Ok(())
    }

    /// Sends one message, and notes how it went for the Mail page.
    pub async fn send(&self, message: Message, now: i64) -> Result<(), MailError> {
        self.send_all(vec![message], now).await
    }

    /// Sends several messages over one connection (the settings are read
    /// and the password opened once), and notes how it went.
    pub async fn send_all(&self, messages: Vec<Message>, now: i64) -> Result<(), MailError> {
        if messages.is_empty() {
            return Ok(());
        }
        let (settings, sealed) = self.load().await?.ok_or(MailError::NotSetUp)?;
        let sent = self.send_with(&settings, &sealed, &messages).await;
        let problem = sent.as_ref().err().map(ToString::to_string);
        self.db
            .call(move |connection| match &problem {
                Some(problem) => connection.execute(
                    "UPDATE mail_settings SET last_problem = ?1 WHERE id = 1",
                    [problem],
                ),
                None => connection.execute(
                    "UPDATE mail_settings SET last_problem = NULL, last_sent_at = ?1 WHERE id = 1",
                    [now],
                ),
            })
            .await?;
        sent
    }

    async fn send_with(
        &self,
        settings: &MailSettings,
        sealed: &[u8],
        messages: &[Message],
    ) -> Result<(), MailError> {
        let password = self
            .sealer
            .open(sealed)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or(MailError::PasswordUnreadable)?;
        let built = messages
            .iter()
            .map(|message| message.build(settings))
            .collect::<Result<Vec<_>, _>>()?;
        let connection = Connection {
            host: settings.host.clone(),
            port: settings.port,
            security: settings.security,
            username: settings.username.clone(),
            password,
            trusted_certificate: settings.trusted_certificate.clone(),
        };
        self.sender.send(connection, built).await
    }
}

#[cfg(test)]
mod tests;
