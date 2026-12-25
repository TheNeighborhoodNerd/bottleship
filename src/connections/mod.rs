//! App connections (step 29, `f108`): each app set up once, with its
//! address, its sealed key and, for `https://` with its own certificate, the
//! one certificate the admin confirmed. Widget tiles read through them now;
//! the integration engine (`s51`), the API and onboarding will too.
//!
//! Rules:
//!
//! - **A key only goes where it was typed for.** A connection remembers the
//!   address its key was saved for (`secret_for`); if the address changes,
//!   the key must be typed again, and a key whose address doesn't match is
//!   never opened ([`Connections::target`]).
//! - **A certificate is trusted only after the admin confirms it**
//!   (2026-11-18): Bottleship shows the fingerprint, the admin says it is the
//!   app's, and only that certificate is accepted. A different one stops
//!   every request until the admin confirms again.
//! - Only admins with two-factor change connections, with "Confirm it's you",
//!   and the activity log names them (never their keys).

pub mod find;
mod sign_in;

use std::net::IpAddr;

use rusqlite::{Connection as Sql, OptionalExtension};

use crate::auth::{AuthError, Event, TwoStepAdminSession, WidgetSealer, record_admin_change};
use crate::db::Db;
use crate::fetch::AppAddress;
use crate::widgets::Service;
use crate::widgets::apps::Target;

/// The longest name.
pub const MAX_NAME_CHARS: usize = 60;
/// The longest address kept (the table's limit).
pub const MAX_ADDRESS_CHARS: usize = 300;
/// The longest key or password kept.
pub const MAX_SECRET_BYTES: usize = 512;
/// The kind for an app Bottleship has no reader for yet.
pub const OTHER: &str = "other";

/// One app connection, as the admin sees it (never its key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConnection {
    pub id: i64,
    pub name: String,
    /// A widget service's key (`sonarr`…) or [`OTHER`].
    pub kind: String,
    pub address: String,
    /// A key is saved, for this address.
    pub has_secret: bool,
    /// The confirmed certificate's SHA-256, if it has its own.
    pub certificate: Option<Vec<u8>>,
    /// How many widget tiles and board items read through it.
    pub tiles: i64,
    /// The domain accounts are made under (step 45d), if set.
    pub account_domain: Option<String>,
    /// The address people open the app at when it has no gate (Invites P4),
    /// as a plain `host` or `host:port`; shown on join pages.
    pub public_address: Option<String>,
}

/// What an admin typed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConnectionForm {
    pub name: String,
    pub kind: String,
    pub address: String,
    /// Empty: keep the saved one (only while the address is unchanged).
    pub secret: String,
    /// "This app uses its own certificate".
    pub own_certificate: bool,
    /// The fingerprint the admin confirmed on the page (hex), if any.
    pub confirmed_certificate: Option<String>,
    /// The domain accounts are made under (a Matrix server name, a mail
    /// domain); empty for none (step 45d).
    pub account_domain: String,
    /// The address people open the app at (`jellyfin.example.com`,
    /// `192.168.1.5:8096`); empty for none. A typed `https://` and a
    /// closing `/` are dropped.
    pub public_address: String,
}

/// Why a connection wasn't saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionRefused {
    Name,
    NameTaken,
    Kind,
    /// Its widgets read it as one app: the kind can't change under them.
    KindInUse,
    Address,
    /// The address holds this character in its path, which isn't read.
    AddressCharacter(char),
    /// The address leads somewhere Bottleship never reads from.
    AddressForbidden,
    Secret,
    /// The address changed: type the key again.
    SecretNeededAgain,
    /// "Its own certificate" only goes with https.
    CertificateNeedsHttps,
    /// Bottleship fetched the app's certificate: the admin confirms it is
    /// the app's (this fingerprint, hex) before it is trusted.
    ConfirmCertificate(String),
    /// The certificate couldn't be fetched. Holds why.
    CertificateUnreachable(String),
    /// The confirmed fingerprint isn't what the app shows now.
    CertificateDiffers(String),
    /// The account domain isn't a plain host name (`example.com`).
    AccountDomain,
    /// The address people open the app at isn't a host name or address with
    /// an optional port.
    PublicAddress,
}

/// What Test found out about a connection typed on the form, before it is
/// saved: whether it answered, a few lines of what it said (a version, a
/// count) and the libraries it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tested {
    pub checked: Checked,
    pub facts: Vec<String>,
    pub libraries: Vec<String>,
}

/// What [`Connections::check`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checked {
    /// The app answered as expected (a widget kind: its lines were read).
    Works,
    /// A widget kind's reader said what went wrong.
    Problem(crate::widgets::Problem),
    /// An "other" app answered with this status.
    Answered(u16),
}

/// A kind of the right shape: "other", or an integration key (whether that
/// integration is available is checked against the registry).
pub fn kind_ok(kind: &str) -> bool {
    kind == OTHER || Service::from_key(kind).is_some()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if text.len() != 64 {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

/// A fingerprint as people compare it: `AB:CD:…`.
pub fn shown_fingerprint(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn secret_ok(secret: &str) -> bool {
    secret.len() <= MAX_SECRET_BYTES && !secret.chars().any(char::is_control)
}

/// The app connections, kept in Bottleship's database.
#[derive(Clone)]
pub struct Connections {
    db: Db,
    sealer: WidgetSealer,
}

impl Connections {
    pub fn new(db: Db, sealer: WidgetSealer) -> Self {
        Self { db, sealer }
    }

    async fn run<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Sql) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let result = work(&transaction)?;
                transaction.commit()?;
                Ok(result)
            })
            .await
            .map_err(AuthError::Db)
    }

    pub async fn list(&self) -> Result<Vec<AppConnection>, AuthError> {
        self.db
            .read(|db| list(db, None))
            .await
            .map_err(AuthError::Db)
    }

    pub async fn get(&self, id: i64) -> Result<Option<AppConnection>, AuthError> {
        self.db
            .read(move |db| Ok(list(db, Some(id))?.into_iter().next()))
            .await
            .map_err(AuthError::Db)
    }

    /// Where to ask a connection, the certificate to trust, and its key
    /// (only if it was saved for this very address).
    pub async fn target(&self, id: i64) -> Result<Option<Reach>, AuthError> {
        let sealer = self.sealer.clone();
        self.db
            .read(move |db| target(db, &sealer, id))
            .await
            .map_err(AuthError::Db)
    }

    /// Checks the form, and for "its own certificate" fetches the
    /// certificate for the admin to confirm. `id` is `None` for a new one.
    async fn checked(
        &self,
        id: Option<i64>,
        form: &ConnectionForm,
    ) -> Result<Result<(AppAddress, Option<Vec<u8>>), ConnectionRefused>, AuthError> {
        let name = form.name.trim();
        if name.is_empty()
            || name.chars().count() > MAX_NAME_CHARS
            || name.chars().any(char::is_control)
        {
            return Ok(Err(ConnectionRefused::Name));
        }
        // A kind that is an available integration (or "other"), checked
        // against the registry (review, 2026-11-18).
        let kind = form.kind.clone();
        let integration = if kind == OTHER || !kind_ok(&kind) {
            None
        } else {
            self.db
                .read(move |db| crate::integrations::registry::find(db, &kind))
                .await
                .map_err(AuthError::Db)?
        };
        if form.kind != OTHER && integration.is_none() {
            return Ok(Err(ConnectionRefused::Kind));
        }
        // The weather's "key" is a place: `latitude,longitude` (step 45e).
        if !form.secret.is_empty()
            && crate::integrations::key_is_place_for(&form.kind, integration.as_ref())
            && crate::integrations::place(&form.secret).is_none()
        {
            return Ok(Err(ConnectionRefused::Secret));
        }
        // A stock symbol, a game server's name or `owner/repo` goes into the
        // address, so it is plain or refused.
        if !form.secret.is_empty()
            && crate::integrations::key_is_path_for(&form.kind, integration.as_ref())
            && !crate::integrations::path_key_ok(&form.secret)
        {
            return Ok(Err(ConnectionRefused::Secret));
        }
        if form.address.trim().len() > MAX_ADDRESS_CHARS {
            return Ok(Err(ConnectionRefused::Address));
        }
        let Some(address) = AppAddress::parse_connection(&form.address) else {
            return Ok(Err(match AppAddress::refused_character(&form.address) {
                Some(character) => ConnectionRefused::AddressCharacter(character),
                None => ConnectionRefused::Address,
            }));
        };
        if matches!(
            crate::fetch::vet(&address.host, address.port).await,
            Err(crate::fetch::FetchError::NotAllowed)
        ) {
            return Ok(Err(ConnectionRefused::AddressForbidden));
        }
        if !secret_ok(&form.secret) {
            return Ok(Err(ConnectionRefused::Secret));
        }
        let domain = form.account_domain.trim();
        if !domain.is_empty() && !crate::onboarding::domain_ok(domain) {
            return Ok(Err(ConnectionRefused::AccountDomain));
        }
        if !form.public_address.trim().is_empty() && public_address(&form.public_address).is_none()
        {
            return Ok(Err(ConnectionRefused::PublicAddress));
        }
        let name = name.to_string();
        let saved = self
            .db
            .read(move |db| {
                let taken: Option<i64> = db
                    .prepare("SELECT id FROM app_connections WHERE name = ?1")?
                    .query_row([&name], |row| row.get(0))
                    .optional()?;
                let before: Option<(Option<String>, bool, Option<Vec<u8>>)> = match id {
                    None => None,
                    Some(id) => db
                        .prepare(
                            "SELECT secret_for, secret IS NOT NULL, certificate
                             FROM app_connections WHERE id = ?1",
                        )?
                        .query_row([id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                        .optional()?,
                };
                Ok((taken, before))
            })
            .await
            .map_err(AuthError::Db)?;
        let (taken, before) = saved;
        if taken.is_some_and(|taken| Some(taken) != id) {
            return Ok(Err(ConnectionRefused::NameTaken));
        }
        // A saved key is only ever sent where it was typed for.
        if form.secret.is_empty()
            && let Some((secret_for, true, _)) = &before
            && secret_for.as_deref() != Some(address.to_string().as_str())
        {
            return Ok(Err(ConnectionRefused::SecretNeededAgain));
        }
        if !form.own_certificate {
            return Ok(Ok((address, None)));
        }
        if !address.secure {
            return Ok(Err(ConnectionRefused::CertificateNeedsHttps));
        }
        // the admin confirms the certificate before it is trusted.
        let shown = match crate::fetch::certificate_of(&address).await {
            Ok(shown) => shown,
            Err(error) => {
                return Ok(Err(ConnectionRefused::CertificateUnreachable(
                    error.to_string(),
                )));
            }
        };
        match form.confirmed_certificate.as_deref().and_then(unhex) {
            Some(confirmed) if confirmed == shown => Ok(Ok((address, Some(shown)))),
            Some(_) => Ok(Err(ConnectionRefused::CertificateDiffers(
                crate::auth::hex(&shown),
            ))),
            None => Ok(Err(ConnectionRefused::ConfirmCertificate(
                crate::auth::hex(&shown),
            ))),
        }
    }

    /// Asks the app typed on the form once, without saving anything. `id` is
    /// the connection being changed (its saved key is used while the address
    /// is the one it was saved for), or `None` for a new one.
    pub async fn test_form(
        &self,
        id: Option<i64>,
        form: &ConnectionForm,
        now: i64,
    ) -> Result<Result<Tested, ConnectionRefused>, AuthError> {
        let (address, certificate) = match self.checked(id, form).await? {
            Ok(checked) => checked,
            Err(refused) => return Ok(Err(refused)),
        };
        let secret = if form.secret.is_empty() {
            match id {
                Some(id) => match self.target(id).await? {
                    Some((_, Ok(saved))) => saved,
                    Some((_, Err(()))) => {
                        return Ok(Ok(Tested {
                            checked: Checked::Problem(crate::widgets::Problem::NoKey),
                            facts: Vec::new(),
                            libraries: Vec::new(),
                        }));
                    }
                    None => None,
                },
                None => None,
            }
        } else {
            Some(form.secret.clone())
        };
        let target = Target {
            address,
            trusted: certificate,
        };
        let kind = form.kind.clone();
        let integration = self
            .db
            .read(move |db| crate::integrations::registry::find(db, &kind))
            .await
            .map_err(AuthError::Db)?;
        let tested = match integration {
            Some(integration) => {
                match crate::widgets::apps::read_from(
                    Some(&integration),
                    &target,
                    secret.as_deref(),
                    now,
                )
                .await
                {
                    Ok(lines) => {
                        let facts = lines
                            .iter()
                            .take(3)
                            .map(|line| {
                                if line.sub.is_empty() {
                                    line.main.clone()
                                } else {
                                    format!("{} {}", line.main, line.sub)
                                }
                            })
                            .filter(|fact| !fact.trim().is_empty())
                            .collect();
                        let libraries = crate::integrations::read_libraries(
                            &integration,
                            &target,
                            secret.as_deref().unwrap_or_default(),
                        )
                        .await
                        .map(|found| found.into_iter().map(|(name, _)| name).collect())
                        .unwrap_or_default();
                        Tested {
                            checked: Checked::Works,
                            facts,
                            libraries,
                        }
                    }
                    Err(problem) => Tested {
                        checked: Checked::Problem(problem),
                        facts: Vec::new(),
                        libraries: Vec::new(),
                    },
                }
            }
            None => {
                let asked = crate::fetch::send_trusting(
                    &target.address,
                    &crate::fetch::Request {
                        method: "GET",
                        path: "/",
                        headers: &[],
                        json: None,
                        form: None,
                    },
                    target.trusted.as_deref(),
                )
                .await;
                Tested {
                    checked: match asked {
                        Ok(answer) => Checked::Answered(answer.status),
                        Err(error) => Checked::Problem(crate::widgets::Problem::Unreachable(
                            error.to_string(),
                        )),
                    },
                    facts: Vec::new(),
                    libraries: Vec::new(),
                }
            }
        };
        Ok(Ok(tested))
    }

    /// Adds a connection.
    pub async fn add(
        &self,
        who: &TwoStepAdminSession,
        form: &ConnectionForm,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<i64, ConnectionRefused>, AuthError> {
        let (address, certificate) = match self.checked(None, form).await? {
            Ok(checked) => checked,
            Err(refused) => return Ok(Err(refused)),
        };
        let (name, kind, secret) = (
            form.name.trim().to_string(),
            form.kind.clone(),
            form.secret.clone(),
        );
        let domain = Some(form.account_domain.trim().to_string()).filter(|d| !d.is_empty());
        let public = public_address(&form.public_address);
        let sealer = self.sealer.clone();
        let admin = who.as_admin();
        let id = self
            .run(move |db| {
                let address = address.to_string();
                db.execute(
                    "INSERT INTO app_connections (name, kind, address, certificate, created_at, account_domain, public_address)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    (&name, &kind, &address, &certificate, now, &domain, &public),
                )?;
                let id = db.last_insert_rowid();
                if !secret.is_empty() {
                    seal_into(db, &sealer, id, &secret, &address)?;
                }
                record_admin_change(
                    db,
                    now,
                    &admin,
                    Event::SettingChanged,
                    "app connection",
                    Some(("", name.as_str())),
                    from,
                )?;
                Ok(id)
            })
            .await?;
        Ok(Ok(id))
    }

    /// Changes a connection. Moving it to another address forgets its
    /// tiles' last news (it may be another app).
    pub async fn save(
        &self,
        who: &TwoStepAdminSession,
        id: i64,
        form: &ConnectionForm,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<(), ConnectionRefused>, AuthError> {
        let (address, certificate) = match self.checked(Some(id), form).await? {
            Ok(checked) => checked,
            Err(refused) => return Ok(Err(refused)),
        };
        let (name, kind, secret) = (
            form.name.trim().to_string(),
            form.kind.clone(),
            form.secret.clone(),
        );
        let domain = Some(form.account_domain.trim().to_string()).filter(|d| !d.is_empty());
        let public = public_address(&form.public_address);
        let sealer = self.sealer.clone();
        let admin = who.as_admin();
        self.run(move |db| {
            let address = address.to_string();
            let before: Option<(String, String)> = db
                .prepare("SELECT address, kind FROM app_connections WHERE id = ?1")?
                .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()?;
            let Some((before, before_kind)) = before else {
                return Ok(Ok(()));
            };
            let tiles: i64 = db.query_row(
                "SELECT COUNT(*) FROM widgets WHERE connection_id = ?1",
                [id],
                |row| row.get(0),
            )?;
            let items = crate::boards::reads::uses(db, id)?;
            if before_kind != kind && tiles + items > 0 {
                return Ok(Err(ConnectionRefused::KindInUse));
            }
            db.execute(
                "UPDATE app_connections SET name = ?1, kind = ?2, address = ?3, certificate = ?4,
                 account_domain = ?6, public_address = ?7 WHERE id = ?5",
                (&name, &kind, &address, &certificate, id, &domain, &public),
            )?;
            if before != address {
                if secret.is_empty() {
                    db.execute(
                        "UPDATE app_connections SET secret = NULL, secret_for = NULL WHERE id = ?1",
                        [id],
                    )?;
                }
                db.execute(
                    "UPDATE widgets SET fetch_from = ?1, result = NULL, fetched_at = NULL,
                         problem = NULL WHERE connection_id = ?2",
                    (&address, id),
                )?;
            }
            if !secret.is_empty() {
                seal_into(db, &sealer, id, &secret, &address)?;
            }
            record_admin_change(
                db,
                now,
                &admin,
                Event::SettingChanged,
                "app connection",
                Some(("", name.as_str())),
                from,
            )?;
            Ok(Ok(()))
        })
        .await
    }

    /// Removes a connection. Its tiles stay, reading nothing until given
    /// another (they say so).
    pub async fn remove(
        &self,
        who: &TwoStepAdminSession,
        id: i64,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let admin = who.as_admin();
        self.run(move |db| {
            let name: Option<String> = db
                .prepare("SELECT name FROM app_connections WHERE id = ?1")?
                .query_row([id], |row| row.get(0))
                .optional()?;
            let Some(name) = name else {
                return Ok(());
            };
            db.execute(
                "UPDATE widgets SET result = NULL, problem = 'no_key' WHERE connection_id = ?1",
                [id],
            )?;
            db.execute("DELETE FROM app_connections WHERE id = ?1", [id])?;
            record_admin_change(
                db,
                now,
                &admin,
                Event::SettingChanged,
                "app connection",
                Some((name.as_str(), "")),
                from,
            )?;
            Ok(())
        })
        .await
    }

    /// Asks the app once ("Check it").
    pub async fn check(&self, id: i64, now: i64) -> Result<Option<Checked>, AuthError> {
        let Some(connection) = self.get(id).await? else {
            return Ok(None);
        };
        let Some((target, secret)) = self.target(id).await? else {
            return Ok(None);
        };
        let Ok(secret) = secret else {
            return Ok(Some(Checked::Problem(crate::widgets::Problem::NoKey)));
        };
        let integration = self
            .db
            .read({
                let kind = connection.kind.clone();
                move |db| crate::integrations::registry::find(db, &kind)
            })
            .await
            .map_err(AuthError::Db)?;
        Ok(Some(match integration {
            Some(integration) => {
                match crate::widgets::apps::read_from(
                    Some(&integration),
                    &target,
                    secret.as_deref(),
                    now,
                )
                .await
                {
                    Ok(_) => Checked::Works,
                    Err(problem) => Checked::Problem(problem),
                }
            }
            None => {
                let asked = crate::fetch::send_trusting(
                    &target.address,
                    &crate::fetch::Request {
                        method: "GET",
                        path: "/",
                        headers: &[],
                        json: None,
                        form: None,
                    },
                    target.trusted.as_deref(),
                )
                .await;
                match asked {
                    Ok(answer) => Checked::Answered(answer.status),
                    Err(error) => {
                        Checked::Problem(crate::widgets::Problem::Unreachable(error.to_string()))
                    }
                }
            }
        }))
    }

    /// Moves widget tiles from before step 29 onto connections: one per app
    /// and address (and key), the key opened with the tile's seal and sealed
    /// again for the connection. Run at start; a tile whose key won't open is
    /// moved without one (it says so). Returns how many tiles moved.
    pub async fn move_old_tiles(&self, now: i64) -> Result<usize, AuthError> {
        let sealer = self.sealer.clone();
        self.run(move |db| move_old_tiles(db, &sealer, now)).await
    }
}

pub(crate) fn seal_into(
    db: &Sql,
    sealer: &WidgetSealer,
    id: i64,
    secret: &str,
    address: &str,
) -> rusqlite::Result<()> {
    // The weather's place is kept rounded to 1 decimal (about 10 km), never
    // as typed; one that isn't a place isn't kept at all (step 45e).
    let kind: Option<String> = db
        .prepare("SELECT kind FROM app_connections WHERE id = ?1")?
        .query_row([id], |row| row.get(0))
        .optional()?;
    let place = match kind {
        Some(kind) => {
            let integration = crate::integrations::registry::find(db, &kind)?;
            crate::integrations::key_is_place_for(&kind, integration.as_ref())
        }
        None => false,
    };
    let rounded;
    let secret = if place {
        match crate::integrations::place_kept(secret) {
            Some(kept) => {
                rounded = kept;
                rounded.as_str()
            }
            None => return Ok(()),
        }
    } else {
        secret
    };
    let sealed = sealer
        .seal_connection(id, secret)
        .map_err(|_| rusqlite::Error::InvalidQuery)?;
    db.execute(
        "UPDATE app_connections SET secret = ?1, secret_for = ?2 WHERE id = ?3",
        (&sealed, address, id),
    )?;
    Ok(())
}

/// The address people open an app at, as kept: a plain lower-case `host` or
/// `host:port` (a typed `http://` or `https://` and a closing `/` are
/// dropped), or `None` when it is empty or isn't one. Only ever shown, never
/// fetched, so it isn't vetted like the address Bottleship itself uses.
pub fn public_address(typed: &str) -> Option<String> {
    let typed = typed.trim().to_ascii_lowercase();
    let rest = typed
        .strip_prefix("https://")
        .or_else(|| typed.strip_prefix("http://"))
        .unwrap_or(&typed)
        .trim_end_matches('/');
    if rest.is_empty() || rest.contains(['/', '?', '#', '@', ' ']) {
        return None;
    }
    // Reads the same way the app's own address does (host, optional port).
    AppAddress::parse_connection(&format!("https://{rest}"))?;
    Some(rest.to_string())
}

fn list(db: &Sql, only: Option<i64>) -> rusqlite::Result<Vec<AppConnection>> {
    let rows = db
        .prepare(
            "SELECT c.id, c.name, c.kind, c.address, c.secret IS NOT NULL AND c.secret_for = c.address,
                    c.certificate, (SELECT COUNT(*) FROM widgets w WHERE w.connection_id = c.id)
                        + (SELECT COUNT(*) FROM tiles t, json_each(t.options, '$.connections') one
                            WHERE json_type(t.options, '$.connections') = 'array'
                              AND one.value = c.id)
                        + (SELECT COUNT(*) FROM query_graphs g WHERE g.connection_id = c.id),
                    c.account_domain, c.public_address
             FROM app_connections c WHERE ?1 IS NULL OR c.id = ?1 ORDER BY c.name",
        )?
        .query_map([only], |row| {
            Ok(AppConnection {
                id: row.get(0)?,
                name: row.get(1)?,
                kind: row.get(2)?,
                address: row.get(3)?,
                has_secret: row.get(4)?,
                certificate: row.get(5)?,
                tiles: row.get(6)?,
                account_domain: row.get(7)?,
                public_address: row.get(8)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Where to ask a connection, and its key: `Err` when one is saved for this
/// address but won't open (it needs typing again).
pub type Reach = (Target, Result<Option<String>, ()>);

/// A connection's address, sealed key, the address it was saved for, and its
/// certificate.
type StoredTarget = (String, Option<Vec<u8>>, Option<String>, Option<Vec<u8>>);

/// Where to ask, the trusted certificate, and the key, in a read.
pub fn target(db: &Sql, sealer: &WidgetSealer, id: i64) -> rusqlite::Result<Option<Reach>> {
    let row: Option<StoredTarget> = db
        .prepare(
            "SELECT address, secret, secret_for, certificate FROM app_connections WHERE id = ?1",
        )?
        .query_row([id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .optional()?;
    let Some((address_text, secret, secret_for, certificate)) = row else {
        return Ok(None);
    };
    let Some(address) = AppAddress::parse_connection(&address_text) else {
        return Ok(None);
    };
    // A key only goes to the address it was saved for. One saved for it
    // that won't open (another key file, or copied from another connection)
    // is `Err`: it needs typing again.
    let secret = match (secret, secret_for) {
        (Some(sealed), Some(saved_for)) if saved_for == address_text => {
            sealer.open_connection(id, &sealed).map(Some).ok_or(())
        }
        _ => Ok(None),
    };
    Ok(Some((
        Target {
            address,
            trusted: certificate,
        },
        secret,
    )))
}

/// What a widget reads: which app, where, and the connection the admin
/// picked for it, if any (#651).
#[derive(Debug, Clone, Copy)]
pub struct Reads<'a> {
    pub service: &'a Service,
    pub address: &'a str,
    pub picked: Option<i64>,
}

/// Finds or makes the connection a widget's typed app and address use, or
/// takes the picked one, and links the tile to it. A typed key goes on
/// the connection (one app, one key). Inside the tile's own transaction.
pub fn link_widget(
    db: &Sql,
    sealer: &WidgetSealer,
    tile: i64,
    reads: Reads<'_>,
    typed_secret: Option<&str>,
    now: i64,
) -> rusqlite::Result<i64> {
    let Reads {
        service,
        address,
        picked,
    } = reads;
    let id = match connection_for(db, tile, service, address, picked)? {
        Some(id) => id,
        // A picked connection that doesn't fit is never swapped for
        // another or made anew (#651); the caller refused it already, so
        // this is only a connection removed in between.
        None if picked.is_some() => return Err(rusqlite::Error::QueryReturnedNoRows),
        None => {
            let name = free_name(db, &app_name(db, service.key())?)?;
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at) VALUES (?1, ?2, ?3, ?4)",
                (&name, service.key(), address, now),
            )?;
            db.last_insert_rowid()
        }
    };
    if let Some(secret) = typed_secret {
        seal_into(db, sealer, id, secret, address)?;
    }
    // News read through another connection isn't shown as this one's.
    db.execute(
        "UPDATE widgets SET result = NULL, fetched_at = NULL, problem = NULL
         WHERE tile_id = ?2 AND connection_id IS NOT NULL AND connection_id != ?1",
        (id, tile),
    )?;
    db.execute(
        "UPDATE widgets SET connection_id = ?1, secret = NULL, needs_move = 0 WHERE tile_id = ?2",
        (id, tile),
    )?;
    Ok(id)
}

/// The connection a widget with this app and address reads through. One
/// the admin picked (#651) is that one and no other, and only if it is
/// this app at this address: otherwise `None`, never the next best.
/// With none picked: its own while they're unchanged (review, 2026-11-18:
/// never moved to another one by an unrelated edit), else the first for
/// that app and address.
pub fn connection_for(
    db: &Sql,
    tile: i64,
    service: &Service,
    address: &str,
    picked: Option<i64>,
) -> rusqlite::Result<Option<i64>> {
    if let Some(picked) = picked {
        return db
            .prepare("SELECT id FROM app_connections WHERE id = ?1 AND kind = ?2 AND address = ?3")?
            .query_row((picked, service.key(), address), |row| row.get(0))
            .optional();
    }
    let own: Option<i64> = db
        .prepare(
            "SELECT c.id FROM widgets w JOIN app_connections c ON c.id = w.connection_id
             WHERE w.tile_id = ?1 AND c.kind = ?2 AND c.address = ?3",
        )?
        .query_row((tile, service.key(), address), |row| row.get(0))
        .optional()?;
    if own.is_some() {
        return Ok(own);
    }
    db.prepare(
        "SELECT id FROM app_connections WHERE kind = ?1 AND address = ?2 ORDER BY id LIMIT 1",
    )?
    .query_row((service.key(), address), |row| row.get(0))
    .optional()
}

/// Whether the connection a widget would use is shared with other tiles: a
/// key typed on the widget form must then be changed on the App connections
/// page instead (with "Confirm it's you" and its own log entry).
pub fn shared_with_others(
    db: &Sql,
    tile: i64,
    service: &Service,
    address: &str,
    picked: Option<i64>,
) -> rusqlite::Result<bool> {
    let Some(id) = connection_for(db, tile, service, address, picked)? else {
        return Ok(false);
    };
    let by_tiles = db
        .prepare("SELECT 1 FROM widgets WHERE connection_id = ?1 AND tile_id != ?2")?
        .query_row((id, tile), |_| Ok(()))
        .optional()?
        .is_some();
    Ok(by_tiles || crate::boards::reads::uses(db, id)? > 0)
}

/// The app's name from its integration ("Sonarr"), or its key.
fn app_name(db: &Sql, key: &str) -> rusqlite::Result<String> {
    Ok(crate::integrations::registry::find(db, key)?
        .map_or_else(|| key.to_string(), |integration| integration.name))
}

/// "Sonarr", or "Sonarr 2"… if taken.
pub(crate) fn free_name(db: &Sql, base: &str) -> rusqlite::Result<String> {
    let mut number = 1;
    loop {
        let name = if number == 1 {
            base.to_string()
        } else {
            format!("{base} {number}")
        };
        let taken = db
            .prepare("SELECT 1 FROM app_connections WHERE name = ?1")?
            .query_row([&name], |_| Ok(()))
            .optional()?
            .is_some();
        if !taken {
            return Ok(name);
        }
        number += 1;
    }
}

fn move_old_tiles(db: &Sql, sealer: &WidgetSealer, now: i64) -> rusqlite::Result<usize> {
    let rows: Vec<(i64, String, String, Option<Vec<u8>>)> = db
        .prepare(
            "SELECT tile_id, service, fetch_from, secret FROM widgets
             WHERE needs_move = 1 ORDER BY tile_id",
        )?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut moved = 0;
    for (tile, service, address, sealed) in rows {
        let Some(service) = Service::from_key(&service) else {
            continue;
        };
        // An address the connections table can't hold stays on the tile's
        // own settings (it reads as before), rather than stopping the move.
        if address.len() > MAX_ADDRESS_CHARS {
            db.execute(
                "UPDATE widgets SET needs_move = 0 WHERE tile_id = ?1",
                [tile],
            )?;
            continue;
        }
        let key = sealed.and_then(|sealed| sealer.open(tile, &sealed));
        // Same app and address: share a connection, unless its key differs.
        let candidates: Vec<i64> = db
            .prepare("SELECT id FROM app_connections WHERE kind = ?1 AND address = ?2 ORDER BY id")?
            .query_map((service.key(), &address), |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut chosen = None;
        for id in candidates {
            let theirs = target(db, sealer, id)?.and_then(|(_, secret)| secret.ok().flatten());
            if theirs == key {
                chosen = Some(id);
                break;
            }
        }
        let id = match chosen {
            Some(id) => id,
            None => {
                let name = free_name(db, &app_name(db, service.key())?)?;
                db.execute(
                    "INSERT INTO app_connections (name, kind, address, created_at) VALUES (?1, ?2, ?3, ?4)",
                    (&name, service.key(), &address, now),
                )?;
                let id = db.last_insert_rowid();
                if let Some(key) = &key {
                    seal_into(db, sealer, id, key, &address)?;
                }
                id
            }
        };
        db.execute(
            "UPDATE widgets SET connection_id = ?1, secret = NULL, needs_move = 0 WHERE tile_id = ?2",
            (id, tile),
        )?;
        moved += 1;
    }
    Ok(moved)
}

/// Whether an address is plain `http://` to a machine that isn't plainly on
/// the same network: not loopback, not a private or link-local IP, and not
/// a single-label name (a container name beside Bottleship). A connection
/// that makes accounts sends a key that can make mailboxes, so this is
/// warned about on the connection page (step 45, Stalwart).
pub fn plain_http_exposed(address: &str) -> bool {
    let Some(parsed) = crate::fetch::AppAddress::parse_connection(address) else {
        return false;
    };
    if parsed.secure {
        return false;
    }
    let host = parsed.host.trim_matches(['[', ']']);
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return !match ip {
            std::net::IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
            std::net::IpAddr::V6(ip) => {
                ip.is_loopback()
                    || (ip.segments()[0] & 0xfe00) == 0xfc00
                    || (ip.segments()[0] & 0xffc0) == 0xfe80
            }
        };
    }
    host.contains('.')
}

#[cfg(test)]
mod tests {
    use super::{plain_http_exposed, public_address};

    #[test]
    fn the_address_people_use_is_kept_as_a_plain_host_and_port() {
        for (typed, kept) in [
            ("jellyfin.example.com", "jellyfin.example.com"),
            ("  Jellyfin.Example.com  ", "jellyfin.example.com"),
            ("https://jellyfin.example.com/", "jellyfin.example.com"),
            ("http://192.168.1.5:8096", "192.168.1.5:8096"),
            ("media.lan:8096", "media.lan:8096"),
        ] {
            assert_eq!(public_address(typed).as_deref(), Some(kept), "{typed}");
        }
        for bad in [
            "",
            "   ",
            "https://",
            "jellyfin.example.com/web/index.html",
            "user@jellyfin.example.com",
            "jelly fin",
            "jellyfin.example.com?x=1",
            "jellyfin.example.com:notaport",
        ] {
            assert_eq!(public_address(bad), None, "{bad}");
        }
    }

    #[test]
    fn plain_http_is_warned_about_only_off_the_local_network() {
        for exposed in [
            "http://mail.example.org",
            "http://mail.example.org:8080",
            "http://203.0.113.9:8080",
            "http://[2001:db8::1]:8080",
        ] {
            assert!(plain_http_exposed(exposed), "{exposed}");
        }
        for fine in [
            "http://127.0.0.1",
            "http://127.0.0.1:8088",
            "http://192.168.104.5",
            "http://192.168.1.9:8080",
            "http://172.17.0.1",
            "http://169.254.1.1",
            "http://[::1]:8080",
            "http://[fd00::5]",
            "http://stalwart",
            "http://stalwart:8080",
            "https://mail.example.org",
            "not an address",
        ] {
            assert!(!plain_http_exposed(fine), "{fine}");
        }
    }
}
