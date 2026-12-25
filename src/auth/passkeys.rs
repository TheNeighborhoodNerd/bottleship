//! Passkeys (step 39, `s40`, `f45`): sign in with a phone, a security key or
//! the computer's own fingerprint or face check, with no password. Built on
//! webauthn-rs.
//!
//! - **Online only.** WebAuthn needs HTTPS and a name: the relying party is
//!   Bottleship's own domain setting (never a request's Host), the origin
//!   `https://<domain>`. Each passkey is kept with the domain it was made
//!   for and only works there.
//! - **Both steps in one.** Passkeys are made and used with user
//!   verification required (the device's PIN, fingerprint or face), so a
//!   passkey sign-in finishes the login with the second step passed.
//! - **Ceremonies** (add, sign in, confirm) keep their challenge in the
//!   database between their two requests: five minutes, used once, by a
//!   random token whose fingerprint alone is stored.
//! - **Same answer**: an unknown name, an account without passkeys and a
//!   wrong passkey all end the same way; for a name without passkeys the
//!   options carry a made-up credential id derived from the name with
//!   Bottleship's key (the same each time, unguessable from outside).

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ghostship_proto::passkey::{Key, Public};
use std::net::IpAddr;
use std::time::Duration;
use webauthn_rs::prelude::COSEKeyType;

use rusqlite::{Connection, OptionalExtension};
use webauthn_rs::prelude::{
    AuthenticationResult, DiscoverableAuthentication, Passkey, PasskeyAuthentication,
    PasskeyRegistration, PublicKeyCredential, RegisterPublicKeyCredential,
    RequestChallengeResponse, Url, Uuid, Webauthn, WebauthnBuilder,
};

use super::activity::{self, Event, Record};
use super::secrets::{self, SecretKey};
use super::service::{
    LoginOutcome, account_by_id, account_by_key, address_wait, read_exposure, store_session,
    username_key,
};
use super::{
    Account, AccountId, Auth, AuthError, CodeProof, Exposure, PasskeyAccepted, UserSession, limits,
};

/// The most passkeys one account may have.
pub const MAX_PASSKEYS: usize = 10;
/// How long a ceremony's challenge waits.
const CEREMONY_SECONDS: i64 = 5 * 60;
/// Names are cut to this.
pub const MAX_NAME: usize = 60;

/// One of an account's passkeys, for its page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasskeyListed {
    pub id: i64,
    pub name: String,
    pub domain: String,
    pub added_at: i64,
    pub last_used_at: Option<i64>,
    /// Made for Bottleship's current domain (usable now).
    pub here: bool,
}

/// What starting a ceremony came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// The options for the browser (JSON) and the ceremony's token.
    Options {
        ceremony: String,
        options: String,
    },
    /// Passkeys need Bottleship online with its domain.
    NotOnline,
    /// Adding: the password was wrong, or the account must sign in again.
    NotProved(super::Proof),
    /// Adding: the account has two-factor codes, and this wasn't one (#514).
    WrongCode,
    /// Adding: no name, or already the most passkeys.
    NameMissing,
    Full,
    /// Confirming: this account has no passkey here.
    NoPasskey,
    TooManyTries {
        wait_seconds: i64,
    },
}

/// What finishing adding a passkey came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    Added,
    /// The browser's answer didn't check out, or the ceremony was over.
    Failed,
}

/// What removing a passkey came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removed {
    Removed,
    /// An online admin's last second step (no code, no other passkey here).
    SecondStepNeeded,
    /// It is the last way into the account.
    LastWay,
    NotFound,
}

/// Bottleship's domain when it is online, else `None`.
fn online_domain(db: &Connection) -> Result<Option<String>, AuthError> {
    if read_exposure(db)? != Exposure::Online {
        return Ok(None);
    }
    let domain: Option<String> = db
        .query_row(
            "SELECT value FROM settings WHERE key = 'caddy_domain'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(domain
        .map(|domain| domain.trim().to_ascii_lowercase())
        .filter(|domain| !domain.is_empty()))
}

/// The relying party for a domain: exactly that name over HTTPS.
fn webauthn(domain: &str) -> Option<Webauthn> {
    let origin = Url::parse(&format!("https://{domain}")).ok()?;
    WebauthnBuilder::new(domain, &origin)
        .ok()?
        .rp_name("Bottleship")
        .timeout(Duration::from_secs(
            u64::try_from(CEREMONY_SECONDS).unwrap_or(300),
        ))
        .build()
        .ok()
}

/// The most passkey-autofill ceremonies open at once from one address (the
/// pages open in one household), kept apart from the typed-name ones.
const AUTOFILL_PER_ADDRESS: i64 = 10;

/// The most sign-in ceremonies open at once from one address, and in all.
const OPEN_PER_ADDRESS: i64 = 20;
const OPEN_IN_ALL: i64 = 2000;

/// Whether one more sign-in may start: not too many open from this
/// address; at the overall limit the oldest made-up ones (for names without
/// passkeys) make room, so a flood can't shut real sign-ins out.
fn room_for_ceremony(db: &Connection, address: &str, now: i64) -> rusqlite::Result<bool> {
    let (here, all): (i64, i64) = db.query_row(
        "SELECT count(*) FILTER (WHERE from_address = ?1), count(*)
           FROM passkey_ceremonies WHERE kind = 'sign_in' AND expires_at > ?2",
        (address, now),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if here >= OPEN_PER_ADDRESS {
        return Ok(false);
    }
    if all >= OPEN_IN_ALL {
        db.execute(
            "DELETE FROM passkey_ceremonies WHERE token_hash IN (
                SELECT token_hash FROM passkey_ceremonies
                 WHERE kind = 'sign_in' AND account_id IS NULL AND expires_at > ?2
                 ORDER BY expires_at LIMIT ?1)",
            (all - OPEN_IN_ALL + 1, now),
        )?;
    }
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
fn store_ceremony(
    db: &Connection,
    kind: &str,
    account: Option<AccountId>,
    name: Option<&str>,
    state: &str,
    domain: &str,
    limit: (Option<&str>, &str),
    now: i64,
) -> Result<String, AuthError> {
    db.execute(
        "DELETE FROM passkey_ceremonies WHERE expires_at <= ?1",
        [now],
    )?;
    // Signing in: at most three open per account from each address (the
    // oldest go), so a flood with real names can't fill the table, and
    // someone elsewhere opening ceremonies for a name can't push out the
    // real person's (audit 2026-11-30, #390).
    if kind == "sign_in"
        && let Some(account) = account
    {
        db.execute(
            "DELETE FROM passkey_ceremonies WHERE token_hash IN (
                SELECT token_hash FROM passkey_ceremonies
                 WHERE kind = 'sign_in' AND account_id = ?1 AND from_address = ?2
                 ORDER BY expires_at DESC LIMIT -1 OFFSET 2)",
            (account.get(), limit.1),
        )?;
    }
    // Adding and confirming: one open per account (a new one replaces it).
    if kind != "sign_in"
        && let Some(account) = account
    {
        db.execute(
            "DELETE FROM passkey_ceremonies WHERE kind = ?1 AND account_id = ?2",
            (kind, account.get()),
        )?;
    }
    let token = secrets::new_token()?;
    db.execute(
        "INSERT INTO passkey_ceremonies
           (token_hash, kind, account_id, name, state, domain, limit_subject, from_address, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        (
            secrets::fingerprint(&token),
            kind,
            account.map(AccountId::get),
            name,
            state,
            domain,
            limit.0,
            limit.1,
            now + CEREMONY_SECONDS,
        ),
    )?;
    Ok(token)
}

/// A ceremony of this kind, taken (it can't be used again): its account, the
/// new passkey's name, its state and domain. `None` if unknown or over.
struct Ceremony {
    account: Option<AccountId>,
    name: Option<String>,
    state: String,
    domain: String,
    limit_subject: Option<String>,
}

fn take_ceremony(
    db: &Connection,
    token: &str,
    kind: &str,
    now: i64,
) -> Result<Option<Ceremony>, AuthError> {
    let hash = secrets::fingerprint(token);
    let found = db
        .query_row(
            "SELECT account_id, name, state, domain, expires_at, limit_subject FROM passkey_ceremonies
              WHERE token_hash = ?1 AND kind = ?2",
            (&hash, kind),
            |row| {
                Ok((
                    Ceremony {
                        account: row.get::<_, Option<i64>>(0)?.map(AccountId::new),
                        name: row.get(1)?,
                        state: row.get(2)?,
                        domain: row.get(3)?,
                        limit_subject: row.get(5)?,
                    },
                    row.get::<_, i64>(4)?,
                ))
            },
        )
        .optional()?;
    db.execute(
        "DELETE FROM passkey_ceremonies WHERE token_hash = ?1",
        [&hash],
    )?;
    Ok(found.and_then(|(ceremony, expires_at)| (expires_at > now).then_some(ceremony)))
}

/// An account's passkeys made for a domain, with their row ids.
fn passkeys_for(
    db: &Connection,
    account: AccountId,
    domain: &str,
) -> rusqlite::Result<Vec<(i64, Passkey)>> {
    let mut statement = db.prepare(
        "SELECT id, credential FROM passkeys WHERE account_id = ?1 AND domain = ?2 ORDER BY id",
    )?;
    let rows = statement.query_map((account.get(), domain), |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut found = Vec::new();
    for row in rows {
        let (id, json) = row?;
        // A row that no longer reads (a library change) is skipped, not fatal.
        if let Ok(passkey) = serde_json::from_str::<Passkey>(&json) {
            found.push((id, passkey));
        }
    }
    Ok(found)
}

/// The id webauthn-rs gives a credential, as stored.
fn credential_key(passkey: &Passkey) -> String {
    secrets::hex(passkey.cred_id().as_ref())
}

/// Options that look like a real sign-in's, for a name with no passkeys: a
/// fresh challenge and a made-up credential id derived from the name with
/// Bottleship's key (the same each time; nobody else can work it out). Read
/// back through webauthn-rs's own type, so it is written out exactly like a
/// real one.
fn decoy_options(
    key: &SecretKey,
    domain: &str,
    name_key: &str,
) -> Result<RequestChallengeResponse, AuthError> {
    use base64::Engine;
    let derive = |n: u8| {
        key.derived(&[b"passkey decoy v2:".as_slice(), name_key.as_bytes(), &[n]].concat())
            .ok_or(AuthError::Random)
    };
    let shape = derive(0)?;
    // Made-up passkeys as real accounts have them, the same each time for
    // this name: mostly one or two (an account with five or more is rare,
    // and does stand out), each id of a length real ones have (16 for many
    // security keys, 20 for Apple's, 32 and 64 for others).
    let count = [1, 1, 1, 1, 1, 2, 2, 2, 3, 4][usize::from(shape[0] % 10)];
    let lengths = [16, 20, 32, 64];
    let encode = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let mut credentials = Vec::new();
    for n in 1..=count {
        let length = lengths[usize::from(shape[n] % 4)];
        let first = derive(u8::try_from(n * 2).unwrap_or(2))?;
        let second = derive(u8::try_from(n * 2 + 1).unwrap_or(3))?;
        let id: Vec<u8> = first
            .iter()
            .chain(second.iter())
            .copied()
            .take(length)
            .collect();
        credentials.push(serde_json::json!({ "type": "public-key", "id": encode(&id) }));
    }
    let challenge: [u8; 32] = secrets::random_bytes()?;
    let options = serde_json::json!({
        "publicKey": {
            "challenge": encode(&challenge),
            "timeout": CEREMONY_SECONDS * 1000,
            "rpId": domain,
            "allowCredentials": credentials,
            "userVerification": "required",
        },
    });
    serde_json::from_value(options).map_err(|_| AuthError::Random)
}

/// Registration options as sent: asking the passkey to be stored on the
/// device or account it lives on ("discoverable"), so the browser can offer
/// it on the username field (passkey autofill) without a name typed first.
/// Phones and computers do this anyway; a hardware key may keep it on the key
/// itself. Passkeys made without this still sign in with a typed name.
fn discoverable_preferred(
    options: &webauthn_rs::prelude::CreationChallengeResponse,
) -> Result<String, AuthError> {
    let mut value = serde_json::to_value(options).map_err(|_| AuthError::Random)?;
    if let Some(selection) = value
        .pointer_mut("/publicKey/authenticatorSelection")
        .and_then(serde_json::Value::as_object_mut)
    {
        selection.insert("residentKey".to_string(), "preferred".into());
    }
    Ok(value.to_string())
}

/// Sign-in options as sent: without the transport hints (made-up options
/// can't have real ones, so real ones go without too).
fn without_transports(options: &RequestChallengeResponse) -> Result<String, AuthError> {
    let mut value = serde_json::to_value(options).map_err(|_| AuthError::Random)?;
    if let Some(list) = value
        .pointer_mut("/publicKey/allowCredentials")
        .and_then(serde_json::Value::as_array_mut)
    {
        for credential in list {
            if let Some(object) = credential.as_object_mut() {
                object.remove("transports");
            }
        }
    }
    Ok(value.to_string())
}

/// A passkey's name, cleaned: no control or direction-changing characters.
fn clean_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(
                    c,
                    '\u{200B}'..='\u{200F}'
                        | '\u{202A}'..='\u{202E}'
                        | '\u{2060}'..='\u{2069}'
                        | '\u{061C}'
                        | '\u{180E}'
                        | '\u{FEFF}'
                )
        })
        .collect();
    kept.trim().chars().take(MAX_NAME).collect()
}

/// What webauthn-rs said, in Bottleship's words, for the activity log.
fn why_refused(error: &webauthn_rs::prelude::WebauthnError) -> String {
    let said = format!("{error:?}");
    if said.contains("Compromise") || said.contains("Counter") {
        "the passkey's counter went backwards: it may have been copied".to_string()
    } else if said.contains("UserNotVerified") || said.contains("Verification") {
        "the device didn't check its owner (PIN, fingerprint or face)".to_string()
    } else if said.contains("Origin") || said.contains("Rp") {
        "the answer was for another web address".to_string()
    } else {
        "the passkey's answer didn't check out".to_string()
    }
}

impl Auth {
    /// An account's passkeys, newest last.
    pub async fn passkeys_of(&self, account: AccountId) -> Result<Vec<PasskeyListed>, AuthError> {
        self.read(move |db, _| {
            let here = online_domain(db)?;
            let mut statement = db.prepare(
                "SELECT id, name, domain, added_at, last_used_at FROM passkeys
                  WHERE account_id = ?1 ORDER BY added_at, id",
            )?;
            let rows = statement.query_map([account.get()], |row| {
                Ok(PasskeyListed {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    domain: row.get(2)?,
                    added_at: row.get(3)?,
                    last_used_at: row.get(4)?,
                    here: false,
                })
            })?;
            let mut listed = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            for passkey in &mut listed {
                passkey.here = here.as_deref() == Some(passkey.domain.as_str());
            }
            Ok(listed)
        })
        .await
    }

    /// Whether passkeys can be used now (online, with a domain), and the
    /// domain.
    pub async fn passkey_domain(&self) -> Result<Option<String>, AuthError> {
        self.read(|db, _| online_domain(db)).await
    }

    /// The account's passkeys for Bottleship's domain as a host takes them
    /// (#610): each one's credential id (base64url) and its public `pk1:`
    /// line. None while Bottleship isn't online.
    pub async fn passkey_lines(
        &self,
        account: AccountId,
    ) -> Result<Vec<(String, String)>, AuthError> {
        self.read(move |db, _| {
            let Some(domain) = online_domain(db)? else {
                return Ok(Vec::new());
            };
            Ok(passkeys_for(db, account, &domain)?
                .into_iter()
                .filter_map(|(_, passkey)| {
                    let id: &[u8] = passkey.cred_id().as_ref();
                    let public = match &passkey.get_public_key().key {
                        COSEKeyType::EC_EC2(key) => {
                            let mut point = vec![4];
                            point.extend_from_slice(key.x.as_ref());
                            point.extend_from_slice(key.y.as_ref());
                            Public::Es256(point)
                        }
                        COSEKeyType::RSA(key) => {
                            Public::Rs256(key.n.as_slice().to_vec(), key.e.to_vec())
                        }
                        COSEKeyType::EC_OKP(key) => Public::Ed25519(key.x.as_slice().to_vec()),
                    };
                    let key = Key {
                        domain: domain.clone(),
                        public,
                    };
                    // Only a line the host can read back.
                    let line = key.line();
                    Key::parse(&line).map(|_| (URL_SAFE_NO_PAD.encode(id), line))
                })
                .collect())
        })
        .await
    }

    /// Starts adding a passkey: proof it's you first (the password, or a
    /// sign-in in the last 10 minutes for accounts without one).
    pub async fn passkey_add_start(
        &self,
        who: &UserSession,
        session_token: &str,
        name: &str,
        (typed_password, typed_code): (&str, &str),
        from: IpAddr,
        now: i64,
    ) -> Result<Started, AuthError> {
        let name = clean_name(name);
        if name.is_empty() {
            return Ok(Started::NameMissing);
        }
        let proof = self
            .prove_it_is_you(who, session_token, typed_password, from, now)
            .await?;
        if proof != super::Proof::Proved {
            return Ok(Started::NotProved(proof));
        }
        let account = who.account_id();
        // A new passkey passes every later check, so an account with a
        // second step proves that too (#514): a code, or with passkeys only,
        // a sign-in with one in the last 10 minutes.
        if self.has_codes(account).await? {
            match self
                .confirm_with_code(account, typed_code, from, now)
                .await?
            {
                CodeProof::Proved => {}
                CodeProof::WrongCode => return Ok(Started::WrongCode),
                CodeProof::TooManyTries { wait_seconds } => {
                    return Ok(Started::TooManyTries { wait_seconds });
                }
            }
        } else if self
            .passkeys_of(account)
            .await?
            .iter()
            .any(|passkey| passkey.here)
            && !self
                .passkey_sign_in_lately(account, session_token, now)
                .await?
        {
            return Ok(Started::NotProved(super::Proof::SignInAgain));
        }
        self.run(move |db, _| {
            let Some(domain) = online_domain(db)? else {
                return Ok(Started::NotOnline);
            };
            let count: i64 = db.query_row(
                "SELECT count(*) FROM passkeys WHERE account_id = ?1",
                [account.get()],
                |row| row.get(0),
            )?;
            if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_PASSKEYS {
                return Ok(Started::Full);
            }
            let Some(row) = super::service::account_row_by_id(db, account)? else {
                return Ok(Started::NotOnline);
            };
            // One WebAuthn user handle per account.
            let handle: Option<String> = db
                .query_row(
                    "SELECT user_handle FROM passkeys WHERE account_id = ?1 LIMIT 1",
                    [account.get()],
                    |row| row.get(0),
                )
                .optional()?;
            let handle = match handle.and_then(|handle| Uuid::parse_str(&handle).ok()) {
                Some(handle) => handle,
                None => Uuid::from_bytes(secrets::random_bytes()?),
            };
            let existing: Vec<_> = passkeys_for(db, account, &domain)?
                .iter()
                .map(|(_, passkey)| passkey.cred_id().clone())
                .collect();
            let Some(webauthn) = webauthn(&domain) else {
                return Ok(Started::NotOnline);
            };
            let Ok((options, state)) = webauthn.start_passkey_registration(
                handle,
                &row.username,
                &row.username,
                Some(existing),
            ) else {
                return Ok(Started::NotOnline);
            };
            let state = serde_json::to_string(&(handle.to_string(), state))
                .map_err(|_| AuthError::Random)?;
            let ceremony = store_ceremony(
                db,
                "add",
                Some(account),
                Some(&name),
                &state,
                &domain,
                (None, ""),
                now,
            )?;
            let options = discoverable_preferred(&options)?;
            Ok(Started::Options { ceremony, options })
        })
        .await
    }

    /// Finishes adding a passkey with the browser's answer.
    pub async fn passkey_add_finish(
        &self,
        who: &UserSession,
        ceremony: &str,
        answer: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<Added, AuthError> {
        let account = who.account_id();
        let (ceremony, answer) = (ceremony.to_string(), answer.to_string());
        self.run(move |db, _| {
            let Some(ceremony) = take_ceremony(db, &ceremony, "add", now)? else {
                return Ok(Added::Failed);
            };
            if ceremony.account != Some(account)
                || online_domain(db)?.as_deref() != Some(ceremony.domain.as_str())
            {
                return Ok(Added::Failed);
            }
            let Ok((handle, state)) =
                serde_json::from_str::<(String, PasskeyRegistration)>(&ceremony.state)
            else {
                return Ok(Added::Failed);
            };
            let Ok(answer) = serde_json::from_str::<RegisterPublicKeyCredential>(&answer) else {
                return Ok(Added::Failed);
            };
            let Some(webauthn) = webauthn(&ceremony.domain) else {
                return Ok(Added::Failed);
            };
            let passkey = match webauthn.finish_passkey_registration(&answer, &state) {
                Ok(passkey) => passkey,
                Err(error) => {
                    let why = why_refused(&error);
                    activity::record(
                        db,
                        now,
                        Record::new(Event::PasskeyRefused, Some(account), Some(from)).subject(&why),
                    )?;
                    return Ok(Added::Failed);
                }
            };
            let name = ceremony.name.unwrap_or_default();
            // Checked again here: several ceremonies at once can't go past it.
            let count: i64 = db.query_row(
                "SELECT count(*) FROM passkeys WHERE account_id = ?1",
                [account.get()],
                |row| row.get(0),
            )?;
            if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_PASSKEYS {
                return Ok(Added::Failed);
            }
            let credential = serde_json::to_string(&passkey).map_err(|_| AuthError::Random)?;
            let inserted = db.execute(
                "INSERT OR IGNORE INTO passkeys
                   (account_id, name, credential_id, credential, domain, user_handle, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                (
                    account.get(),
                    &name,
                    credential_key(&passkey),
                    &credential,
                    &ceremony.domain,
                    &handle,
                    now,
                ),
            )?;
            if inserted == 0 {
                return Ok(Added::Failed);
            }
            activity::record(
                db,
                now,
                Record::new(Event::PasskeyAdded, Some(account), Some(from)).subject(&name),
            )?;
            Ok(Added::Added)
        })
        .await
    }

    /// Removes one of the account's passkeys, never its last way in. The
    /// caller checked the proof.
    pub async fn passkey_remove(
        &self,
        who: &UserSession,
        id: i64,
        from: IpAddr,
        now: i64,
    ) -> Result<Removed, AuthError> {
        let account = who.account_id();
        self.run(move |db, _| {
            let found: Option<(String, String)> = db
                .query_row(
                    "SELECT name, domain FROM passkeys WHERE id = ?1 AND account_id = ?2",
                    (id, account.get()),
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((name, domain)) = found else {
                return Ok(Removed::NotFound);
            };
            // One made for another address can't sign in: never the last way
            // in. One for Bottleship's own address may be, even while at home
            // (it works again once online).
            let configured: Option<String> = db
                .query_row(
                    "SELECT value FROM settings WHERE key = 'caddy_domain'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            let here = online_domain(db)?;
            if configured.as_deref() == Some(domain.as_str()) {
                let Some(ways) = super::links::ways_of(db, account)? else {
                    return Ok(Removed::NotFound);
                };
                // At home, ways in leave out passkeys: count this address's.
                let at_home: i64 = if here.is_none() {
                    db.query_row(
                        "SELECT count(*) FROM passkeys WHERE account_id = ?1 AND domain = ?2",
                        (account.get(), &domain),
                        |row| row.get(0),
                    )?
                } else {
                    0
                };
                if ways.count() + usize::try_from(at_home).unwrap_or(0) <= 1 {
                    return Ok(Removed::LastWay);
                }
            }
            if here.as_deref() == Some(domain.as_str()) {
                // An online admin keeps a second step: the code, or another
                // passkey here.
                let Some(row) = super::service::account_row_by_id(db, account)? else {
                    return Ok(Removed::NotFound);
                };
                let others_here: i64 = db.query_row(
                    "SELECT count(*) FROM passkeys WHERE account_id = ?1 AND domain = ?2 AND id != ?3",
                    (account.get(), &domain, id),
                    |row| row.get(0),
                )?;
                if row.account.role == super::Role::Admin
                    && row.account.second_step == super::SecondStep::NotSetUp
                    && others_here == 0
                {
                    return Ok(Removed::SecondStepNeeded);
                }
            }
            db.execute(
                "DELETE FROM passkeys WHERE id = ?1 AND account_id = ?2",
                (id, account.get()),
            )?;
            // The last second step gone: sessions that passed one no longer
            // count as two-step (#133).
            super::service::downgrade_without_second_step(db, account.get())?;
            activity::record(
                db,
                now,
                Record::new(Event::PasskeyRemoved, Some(account), Some(from)).subject(&name),
            )?;
            Ok(Removed::Removed)
        })
        .await
    }

    /// Starts signing in with a passkey for a name. Always gives options
    /// (made-up ones for a name without passkeys) unless the name or the
    /// address has had too many wrong tries (counted exactly as wrong
    /// passwords for that name would be), the address has too many sign-ins
    /// open, or Bottleship isn't online. Only the address's wrong tries
    /// stop it: the name's and account's never do (#498).
    pub async fn passkey_sign_in_start(
        &self,
        username: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<Started, AuthError> {
        let name_key = username_key(username.trim());
        self.run(move |db, key| {
            if let Some(wait_seconds) = super::service::address_wait(db, from, now)? {
                return Ok(Started::TooManyTries { wait_seconds });
            }
            let Some(domain) = online_domain(db)? else {
                return Ok(Started::NotOnline);
            };
            let address = limits::counted_address(from);
            if !room_for_ceremony(db, &address, now)? {
                return Ok(Started::TooManyTries { wait_seconds: 60 });
            }
            let Some(webauthn) = webauthn(&domain) else {
                return Ok(Started::NotOnline);
            };
            let account = account_by_key(db, &name_key)?.map(|row| row.account.id);
            // What a wrong answer counts against: the account, or the name
            // for one that doesn't exist (as for passwords).
            let subject = match account {
                Some(account) => limits::account_subject(account.get()),
                None => super::service::name_subject(&name_key),
            };
            // No per-account or per-name wait here (#498): a passkey can't be
            // guessed, so wrong passwords aimed at the account must never
            // keep its owner out. The per-address limit above still applies.
            let passkeys: Vec<Passkey> = match account {
                Some(account) => passkeys_for(db, account, &domain)?
                    .into_iter()
                    .map(|(_, passkey)| passkey)
                    .collect(),
                None => Vec::new(),
            };
            let (options, state, account) = if passkeys.is_empty() {
                (decoy_options(key, &domain, &name_key)?, String::new(), None)
            } else {
                let Ok((options, state)) = webauthn.start_passkey_authentication(&passkeys) else {
                    return Ok(Started::NotOnline);
                };
                let state = serde_json::to_string(&state).map_err(|_| AuthError::Random)?;
                (options, state, account)
            };
            let ceremony = store_ceremony(
                db,
                "sign_in",
                account,
                None,
                &state,
                &domain,
                (Some(&subject), &address),
                now,
            )?;
            let options = without_transports(&options)?;
            Ok(Started::Options { ceremony, options })
        })
        .await
    }

    /// Finishes a passkey sign-in: the same answer for every way it can go
    /// wrong; wrong ones count against the address (never against the
    /// account: passkeys skip the per-account limit, #498).
    pub async fn passkey_sign_in_finish(
        &self,
        ceremony: &str,
        answer: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<LoginOutcome, AuthError> {
        let (ceremony, answer) = (ceremony.to_string(), answer.to_string());
        self.run(move |db, _| {
            if let Some(wait_seconds) = super::service::address_wait(db, from, now)? {
                return Ok(LoginOutcome::TooManyTries { wait_seconds });
            }
            let address = limits::address_subject(from);
            // A ceremony that's gone (expired, already used, pushed out) is
            // nobody's wrong try: counting it let someone else's flood block
            // the real person's address (#390). Guessing a token isn't
            // feasible, and the start is limited per address already.
            let Some(ceremony) = take_ceremony(db, &ceremony, "sign_in", now)? else {
                return Ok(LoginOutcome::WrongUsernameOrPassword);
            };
            let subject = ceremony.limit_subject.clone().unwrap_or_default();
            let failed = |db: &Connection, account: Option<AccountId>, why: Option<&str>| {
                // Aimed at the account when there is one, so its own reset
                // clears them (as wrong passwords).
                let aimed = account.map(AccountId::get);
                // Counted against the address only (#498): a wrong passkey
                // answer is no password guess, so it never counts towards
                // blocking the account's password sign-in.
                limits::record_aimed_failure(db, &address, aimed, now)?;
                let record = match (account, why) {
                    (Some(account), Some(why)) => {
                        Record::new(Event::PasskeyRefused, Some(account), Some(from)).subject(why)
                    }
                    _ => Record::new(Event::SignInFailedUnknownName, None, Some(from)),
                };
                activity::record(db, now, record)?;
                Ok::<_, AuthError>(LoginOutcome::WrongUsernameOrPassword)
            };
            let Some(account) = ceremony.account else {
                return failed(db, None, None);
            };
            if let Err(why) = check_passkey(db, account, &ceremony, &answer, now)? {
                return failed(db, Some(account), Some(&why));
            }
            let Some(found) = account_by_id(db, account)? else {
                return Ok(LoginOutcome::WrongUsernameOrPassword);
            };
            limits::clear(db, &subject)?;
            finish_after_passkey(db, found, from, now)
        })
        .await
    }

    /// Starts passkey autofill: the browser offers the passkeys it holds for
    /// this site on the username field, and one choice signs in. The options
    /// name nobody, so nothing here says whether a name exists. An address
    /// keeps its newest few such ceremonies open (people sharing it each have
    /// a page), older ones go, so reloading never uses up its room.
    pub async fn passkey_sign_in_any_start(
        &self,
        from: IpAddr,
        now: i64,
    ) -> Result<Started, AuthError> {
        self.run(move |db, _| start_any(db, from, now)).await
    }

    /// Finishes passkey autofill: the passkey the browser chose says whose
    /// it is (the WebAuthn user handle made when it was added), and is then
    /// checked as one of that account's, exactly as for a typed name. Every
    /// way it can go wrong has the one answer; wrong ones count against the
    /// address.
    pub async fn passkey_sign_in_any_finish(
        &self,
        ceremony: &str,
        answer: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<LoginOutcome, AuthError> {
        let (ceremony, answer) = (ceremony.to_string(), answer.to_string());
        self.run(move |db, _| finish_any(db, &ceremony, &answer, from, now))
            .await
    }

    /// Starts confirming it's you with a passkey (before a major admin
    /// change).
    pub async fn passkey_confirm_start(
        &self,
        account: AccountId,
        now: i64,
    ) -> Result<Started, AuthError> {
        self.run(move |db, _| {
            let Some(domain) = online_domain(db)? else {
                return Ok(Started::NotOnline);
            };
            let passkeys: Vec<Passkey> = passkeys_for(db, account, &domain)?
                .into_iter()
                .map(|(_, passkey)| passkey)
                .collect();
            if passkeys.is_empty() {
                return Ok(Started::NoPasskey);
            }
            let Some(webauthn) = webauthn(&domain) else {
                return Ok(Started::NotOnline);
            };
            let Ok((options, state)) = webauthn.start_passkey_authentication(&passkeys) else {
                return Ok(Started::NotOnline);
            };
            let state = serde_json::to_string(&state).map_err(|_| AuthError::Random)?;
            let ceremony = store_ceremony(
                db,
                "confirm",
                Some(account),
                None,
                &state,
                &domain,
                (None, ""),
                now,
            )?;
            let options = without_transports(&options)?;
            Ok(Started::Options { ceremony, options })
        })
        .await
    }

    /// Finishes confirming with a passkey: this browser counts as confirmed
    /// for 10 minutes, as with the password.
    pub async fn passkey_confirm_finish(
        &self,
        account: AccountId,
        session_token: &str,
        ceremony: &str,
        answer: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let (session_token, ceremony, answer) = (
            session_token.to_string(),
            ceremony.to_string(),
            answer.to_string(),
        );
        self.run(move |db, _| {
            if address_wait(db, from, now)?.is_some() {
                return Ok(false);
            }
            let Some(ceremony) = take_ceremony(db, &ceremony, "confirm", now)? else {
                return Ok(false);
            };
            if ceremony.account != Some(account) {
                return Ok(false);
            }
            if let Err(why) = check_passkey(db, account, &ceremony, &answer, now)? {
                super::service::record_failures(db, account, from, now)?;
                activity::record(
                    db,
                    now,
                    Record::new(Event::PasskeyRefused, Some(account), Some(from)).subject(&why),
                )?;
                return Ok(false);
            }
            db.execute(
                "UPDATE sessions SET confirmed_at = ?1 WHERE token_hash = ?2 AND account_id = ?3",
                (now, secrets::fingerprint(&session_token), account.get()),
            )?;
            Ok(true)
        })
        .await
    }
}

/// Checks a passkey's answer for a ceremony of this account: the domain is
/// still Bottleship's, the signature and challenge check out (webauthn-rs,
/// user verification required), and the passkey is one of the account's.
/// Its counter and flags are saved. `Err(why)` for the activity log.
/// The passkey was proved: the sign-in finishes, unless the account's time is
/// up (#315). Apart so a test can reach it without a real authenticator.
fn finish_after_passkey(
    db: &Connection,
    found: Account,
    from: IpAddr,
    now: i64,
) -> Result<LoginOutcome, AuthError> {
    let account = found.id;
    let done = PasskeyAccepted::for_account(found).finish();
    let Some(open) = super::access_ends::check(db, account, now)? else {
        super::access_ends::log_refused(db, account, from, now)?;
        return Ok(LoginOutcome::AccessEnded);
    };
    Ok(LoginOutcome::LoggedIn(store_session(
        db, done, open, from, now,
    )?))
}

/// [`Auth::passkey_sign_in_any_start`], on a connection.
fn start_any(db: &Connection, from: IpAddr, now: i64) -> Result<Started, AuthError> {
    if let Some(wait_seconds) = super::service::address_wait(db, from, now)? {
        return Ok(Started::TooManyTries { wait_seconds });
    }
    let Some(domain) = online_domain(db)? else {
        return Ok(Started::NotOnline);
    };
    let address = limits::counted_address(from);
    // Several people can share one address (a house, one NAT), each with the
    // page open: the newest few stay, only older ones go. Never more than
    // this many, so reloading can't use up the address's room for typed-name
    // sign-ins. (The made-up ones for unknown names have no state; these have.)
    db.execute(
        "DELETE FROM passkey_ceremonies WHERE rowid IN (
            SELECT rowid FROM passkey_ceremonies
             WHERE kind = 'sign_in' AND account_id IS NULL AND state != ''
               AND from_address = ?1 AND expires_at > ?2
             ORDER BY expires_at DESC, rowid DESC LIMIT -1 OFFSET ?3)",
        (&address, now, AUTOFILL_PER_ADDRESS - 1),
    )?;
    if !room_for_ceremony(db, &address, now)? {
        return Ok(Started::TooManyTries { wait_seconds: 60 });
    }
    let Some(webauthn) = webauthn(&domain) else {
        return Ok(Started::NotOnline);
    };
    let Ok((options, state)) = webauthn.start_discoverable_authentication() else {
        return Ok(Started::NotOnline);
    };
    let state = serde_json::to_string(&state).map_err(|_| AuthError::Random)?;
    let ceremony = store_ceremony(
        db,
        "sign_in",
        None,
        None,
        &state,
        &domain,
        (None, &address),
        now,
    )?;
    let options = without_transports(&options)?;
    Ok(Started::Options { ceremony, options })
}

/// [`Auth::passkey_sign_in_any_finish`], on a connection.
fn finish_any(
    db: &Connection,
    ceremony: &str,
    answer: &str,
    from: IpAddr,
    now: i64,
) -> Result<LoginOutcome, AuthError> {
    if let Some(wait_seconds) = super::service::address_wait(db, from, now)? {
        return Ok(LoginOutcome::TooManyTries { wait_seconds });
    }
    let address = limits::address_subject(from);
    // As in `passkey_sign_in_finish`: a ceremony that is gone is
    // nobody's wrong try.
    let Some(ceremony) = take_ceremony(db, ceremony, "sign_in", now)? else {
        return Ok(LoginOutcome::WrongUsernameOrPassword);
    };
    // Only one started for autofill: it names nobody, and holds a
    // state of its own kind.
    let proved = if ceremony.account.is_some() {
        Err((None, None))
    } else {
        check_discoverable(db, &ceremony, answer, now)?
    };
    let account = match proved {
        Ok(account) => account,
        Err((account, why)) => {
            return sign_in_refused(db, &address, account, why.as_deref(), from, now);
        }
    };
    let Some(found) = account_by_id(db, account)? else {
        return Ok(LoginOutcome::WrongUsernameOrPassword);
    };
    finish_after_passkey(db, found, from, now)
}

/// One wrong sign-in with a passkey: counted against the address (never the
/// account: passkeys skip the per-account limit, #498) and written to the
/// activity log. The answer is always the same.
fn sign_in_refused(
    db: &Connection,
    address: &str,
    account: Option<AccountId>,
    why: Option<&str>,
    from: IpAddr,
    now: i64,
) -> Result<LoginOutcome, AuthError> {
    limits::record_aimed_failure(db, address, account.map(AccountId::get), now)?;
    let record = match (account, why) {
        (Some(account), Some(why)) => {
            Record::new(Event::PasskeyRefused, Some(account), Some(from)).subject(why)
        }
        _ => Record::new(Event::SignInFailedUnknownName, None, Some(from)),
    };
    activity::record(db, now, record)?;
    Ok(LoginOutcome::WrongUsernameOrPassword)
}

/// What a passkey's use changed: the counter and flags, and when.
fn save_used(
    db: &Connection,
    id: i64,
    mut passkey: Passkey,
    result: &AuthenticationResult,
    now: i64,
) -> Result<(), AuthError> {
    passkey.update_credential(result);
    let credential = serde_json::to_string(&passkey).map_err(|_| AuthError::Random)?;
    db.execute(
        "UPDATE passkeys SET credential = ?1, last_used_at = ?2 WHERE id = ?3",
        (&credential, now, id),
    )?;
    Ok(())
}

/// A wrong try: the account it was aimed at, when known, and the words for
/// the activity log.
type Refused = (Option<AccountId>, Option<String>);

/// Checks the answer of a passkey autofill ceremony: the domain is still
/// Bottleship's, the passkey names its account by the user handle, it is one
/// of that account's, and the signature and challenge check out (user
/// verification required). Its counter is saved. `Err` has the account, when
/// known, and the words for the activity log.
fn check_discoverable(
    db: &Connection,
    ceremony: &Ceremony,
    answer: &str,
    now: i64,
) -> Result<Result<AccountId, Refused>, AuthError> {
    let nobody = |why: &str| Ok(Err((None, Some(why.to_string()))));
    if online_domain(db)?.as_deref() != Some(ceremony.domain.as_str()) {
        return nobody("Bottleship's address changed");
    }
    let Ok(state) = serde_json::from_str::<DiscoverableAuthentication>(&ceremony.state) else {
        return nobody("the sign-in had expired");
    };
    let Ok(answer) = serde_json::from_str::<PublicKeyCredential>(answer) else {
        return nobody("the browser's answer couldn't be read");
    };
    let Some(webauthn) = webauthn(&ceremony.domain) else {
        return nobody("Bottleship's address isn't usable");
    };
    let Ok((handle, credential_id)) = webauthn.identify_discoverable_authentication(&answer) else {
        return nobody("the passkey names nobody");
    };
    let key = secrets::hex(credential_id);
    let account: Option<i64> = db
        .query_row(
            "SELECT account_id FROM passkeys WHERE user_handle = ?1 AND domain = ?2 LIMIT 1",
            (handle.to_string(), &ceremony.domain),
            |row| row.get(0),
        )
        .optional()?;
    let Some(account) = account.map(AccountId::new) else {
        return nobody("that passkey isn't any account's");
    };
    let stored = passkeys_for(db, account, &ceremony.domain)?
        .into_iter()
        .find(|(_, passkey)| credential_key(passkey) == key);
    let Some((id, passkey)) = stored else {
        return Ok(Err((
            Some(account),
            Some("that passkey isn't this account's".to_string()),
        )));
    };
    let result = match webauthn.finish_discoverable_authentication_v2(&answer, state, &passkey) {
        Ok(result) => result,
        Err(error) => return Ok(Err((Some(account), Some(why_refused(&error))))),
    };
    save_used(db, id, passkey, &result, now)?;
    Ok(Ok(account))
}

fn check_passkey(
    db: &Connection,
    account: AccountId,
    ceremony: &Ceremony,
    answer: &str,
    now: i64,
) -> Result<Result<(), String>, AuthError> {
    if online_domain(db)?.as_deref() != Some(ceremony.domain.as_str()) {
        return Ok(Err("Bottleship's address changed".to_string()));
    }
    let Ok(state) = serde_json::from_str::<PasskeyAuthentication>(&ceremony.state) else {
        return Ok(Err("the sign-in had expired".to_string()));
    };
    let Ok(answer) = serde_json::from_str::<PublicKeyCredential>(answer) else {
        return Ok(Err("the browser's answer couldn't be read".to_string()));
    };
    let Some(webauthn) = webauthn(&ceremony.domain) else {
        return Ok(Err("Bottleship's address isn't usable".to_string()));
    };
    let result = match webauthn.finish_passkey_authentication(&answer, &state) {
        Ok(result) => result,
        Err(error) => return Ok(Err(why_refused(&error))),
    };
    let key = secrets::hex(result.cred_id().as_ref());
    for (id, mut passkey) in passkeys_for(db, account, &ceremony.domain)? {
        if credential_key(&passkey) != key {
            continue;
        }
        passkey.update_credential(&result);
        let credential = serde_json::to_string(&passkey).map_err(|_| AuthError::Random)?;
        db.execute(
            "UPDATE passkeys SET credential = ?1, last_used_at = ?2 WHERE id = ?3",
            (&credential, now, id),
        )?;
        return Ok(Ok(()));
    }
    Ok(Err("that passkey isn't this account's".to_string()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    fn go_online(db: &Connection, domain: &str) {
        db.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('exposure', 'online'), ('caddy_domain', ?1)",
            [domain],
        )
        .unwrap();
    }

    /// #315: a proved passkey for a member whose time is up makes no session,
    /// and writes the line; for one whose time is not up it signs in.
    #[test]
    fn a_proved_passkey_is_refused_for_an_ended_member() {
        let db = db();
        db.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at, access_until) VALUES
               (2, 'Robin', 'robin', 'x', 'member', 1, 500),
               (3, 'Kit', 'kit', 'x', 'member', 1, NULL);",
        )
        .unwrap();
        let from: IpAddr = "192.168.1.20".parse().unwrap();
        let account = |id| account_by_id(&db, AccountId::new(id)).unwrap().unwrap();
        let sessions = |db: &Connection| -> i64 {
            db.query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))
                .unwrap()
        };
        // Before the end: in.
        assert!(matches!(
            finish_after_passkey(&db, account(2), from, 499).unwrap(),
            LoginOutcome::LoggedIn(_)
        ));
        assert_eq!(sessions(&db), 1);
        // At the end: refused, no new session, one line.
        assert_eq!(
            finish_after_passkey(&db, account(2), from, 500).unwrap(),
            LoginOutcome::AccessEnded
        );
        assert_eq!(sessions(&db), 1);
        let lines: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM activity WHERE event = 'sign_in_refused_access_ended'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(lines, 1);
        // No end: in.
        assert!(matches!(
            finish_after_passkey(&db, account(3), from, 10_000).unwrap(),
            LoginOutcome::LoggedIn(_)
        ));
    }

    #[test]
    fn passkeys_only_online_at_the_own_domain() {
        let db = db();
        assert_eq!(online_domain(&db).unwrap(), None, "home network only");
        go_online(&db, "Example.Test");
        assert_eq!(online_domain(&db).unwrap().as_deref(), Some("example.test"));
        assert!(webauthn("example.test").is_some());
        assert!(webauthn("not a domain").is_none());
    }

    #[test]
    fn a_ceremony_is_used_once_and_runs_out() {
        let db = db();
        let token = store_ceremony(
            &db,
            "sign_in",
            None,
            None,
            "state",
            "example.test",
            (None, ""),
            100,
        )
        .unwrap();
        assert!(
            take_ceremony(&db, &token, "add", 101).unwrap().is_none(),
            "another kind"
        );
        let token = store_ceremony(
            &db,
            "sign_in",
            None,
            None,
            "state",
            "example.test",
            (None, ""),
            100,
        )
        .unwrap();
        assert_eq!(
            take_ceremony(&db, &token, "sign_in", 101)
                .unwrap()
                .unwrap()
                .state,
            "state"
        );
        assert!(
            take_ceremony(&db, &token, "sign_in", 102)
                .unwrap()
                .is_none(),
            "used once"
        );
        let token = store_ceremony(
            &db,
            "sign_in",
            None,
            None,
            "state",
            "example.test",
            (None, ""),
            100,
        )
        .unwrap();
        assert!(
            take_ceremony(&db, &token, "sign_in", 100 + CEREMONY_SECONDS)
                .unwrap()
                .is_none(),
            "ran out"
        );
    }

    #[test]
    fn made_up_options_look_real_and_stay_the_same_for_a_name() {
        let key = SecretKey::random().unwrap();
        let first = decoy_options(&key, "example.test", "alice").unwrap();
        let again = decoy_options(&key, "example.test", "alice").unwrap();
        let other = decoy_options(&key, "example.test", "bob").unwrap();
        let ids = |options: &RequestChallengeResponse| {
            serde_json::to_value(options).unwrap()["publicKey"]["allowCredentials"][0]["id"].clone()
        };
        assert_eq!(ids(&first), ids(&again), "the same each time for a name");
        assert_ne!(ids(&first), ids(&other));
        let shown = serde_json::to_value(&first).unwrap();
        assert_eq!(shown["publicKey"]["rpId"], "example.test");
        assert_eq!(shown["publicKey"]["userVerification"], "required");
        assert_eq!(shown["publicKey"]["timeout"], 300_000);
        assert_ne!(
            serde_json::to_value(&first).unwrap()["publicKey"]["challenge"],
            serde_json::to_value(&again).unwrap()["publicKey"]["challenge"],
            "a fresh challenge each time"
        );
        // Another Bottleship (another key) makes other ids for the same name.
        let elsewhere =
            decoy_options(&SecretKey::random().unwrap(), "example.test", "alice").unwrap();
        assert_ne!(ids(&first), ids(&elsewhere));
    }

    #[test]
    fn made_up_options_carry_no_tells() {
        let key = SecretKey::random().unwrap();
        for name in ["alice", "bob", "carol", "dave", "erin"] {
            let shown: serde_json::Value = serde_json::from_str(
                &without_transports(&decoy_options(&key, "example.test", name).unwrap()).unwrap(),
            )
            .unwrap();
            let public = shown["publicKey"].as_object().unwrap();
            let mut keys: Vec<&str> = public.keys().map(String::as_str).collect();
            keys.sort_unstable();
            assert_eq!(
                keys,
                [
                    "allowCredentials",
                    "challenge",
                    "rpId",
                    "timeout",
                    "userVerification"
                ]
            );
            for credential in public["allowCredentials"].as_array().unwrap() {
                let fields: Vec<&str> = credential
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(String::as_str)
                    .collect();
                assert!(
                    !fields.contains(&"transports"),
                    "no transports, as real ones go out"
                );
            }
        }
    }

    #[test]
    fn starting_sign_ins_is_capped_per_address() {
        let db = db();
        for _ in 0..OPEN_PER_ADDRESS {
            assert!(room_for_ceremony(&db, "203.0.113.9", 100).unwrap());
            store_ceremony(
                &db,
                "sign_in",
                None,
                None,
                "",
                "example.test",
                (Some("name:x"), "203.0.113.9"),
                100,
            )
            .unwrap();
        }
        assert!(
            !room_for_ceremony(&db, "203.0.113.9", 100).unwrap(),
            "that address has enough open"
        );
        assert!(
            room_for_ceremony(&db, "198.51.100.1", 100).unwrap(),
            "another address is fine"
        );
        assert!(
            room_for_ceremony(&db, "203.0.113.9", 100 + CEREMONY_SECONDS).unwrap(),
            "once they run out"
        );
    }

    #[test]
    fn at_the_overall_limit_old_made_up_sign_ins_make_room() {
        let db = db();
        for n in 0..OPEN_IN_ALL {
            let address = format!("192.168.{}.{}", n / 200, n % 200);
            store_ceremony(
                &db,
                "sign_in",
                None,
                None,
                "",
                "example.test",
                (Some("name:x"), &address),
                100 + n,
            )
            .unwrap();
        }
        assert!(
            room_for_ceremony(&db, "198.51.100.7", 100).unwrap(),
            "never refused for the flood"
        );
        let open: i64 = db
            .query_row("SELECT count(*) FROM passkey_ceremonies", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(open < OPEN_IN_ALL, "the oldest made-up ones went");
    }

    #[test]
    fn someone_elsewhere_cant_push_out_a_persons_passkey_sign_in() {
        let db = db();
        db.execute(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at)
             VALUES (1, 'Sam', 'sam', 'x', 'admin', 1)",
            [],
        )
        .unwrap();
        let sam = AccountId::new(1);
        let open = |from: &str, at: i64| {
            store_ceremony(
                &db,
                "sign_in",
                Some(sam),
                None,
                "state",
                "example.test",
                (Some("name:sam"), from),
                at,
            )
            .unwrap()
        };
        let mine = open("198.51.100.7", 100);
        // Someone else opens many for the same name from another address.
        for at in 101..110 {
            open("203.0.113.9", at);
        }
        assert!(
            take_ceremony(&db, &mine, "sign_in", 120).unwrap().is_some(),
            "Sam's own sign-in is still open"
        );
        // From one address, still at most three.
        let open_there: i64 = db
            .query_row(
                "SELECT count(*) FROM passkey_ceremonies WHERE from_address = '203.0.113.9'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(open_there, 3);
    }

    #[test]
    fn a_password_reset_keeps_an_admins_passkeys_but_not_a_members() {
        let db = db();
        db.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at) VALUES
               (1, 'Sam', 'sam', 'x', 'admin', 1), (2, 'Robin', 'robin', 'x', 'member', 1);
             INSERT INTO passkeys (account_id, name, credential_id, credential, domain, user_handle, added_at) VALUES
               (1, 'key', 'a1', '{}', 'example.test', '00000000-0000-0000-0000-000000000001', 1),
               (2, 'key', 'b2', '{}', 'example.test', '00000000-0000-0000-0000-000000000002', 1);",
        )
        .unwrap();
        crate::auth::service::forget_member_passkeys(&db, 1).unwrap();
        crate::auth::service::forget_member_passkeys(&db, 2).unwrap();
        let left: Vec<i64> = db
            .prepare("SELECT account_id FROM passkeys ORDER BY account_id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            left,
            [1],
            "the admin's stays (like their code); the member's goes"
        );
    }

    /// #133: removing the last passkey (no code set up) ends "passed the
    /// second step" for the account's sessions; a code or another passkey
    /// for this address keeps it.
    #[test]
    fn sessions_lose_the_second_step_only_when_none_is_left() {
        let db = db();
        db.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at) VALUES
               (1, 'Sam', 'sam', 'x', 'admin', 1);
             INSERT OR REPLACE INTO settings (key, value) VALUES ('caddy_domain', 'example.test');
             INSERT INTO passkeys (account_id, name, credential_id, credential, domain, user_handle, added_at) VALUES
               (1, 'here', 'a1', '{}', 'example.test', '00000000-0000-0000-0000-000000000001', 1),
               (1, 'elsewhere', 'a2', '{}', 'old.test', '00000000-0000-0000-0000-000000000001', 1);",
        )
        .unwrap();
        let passed = |db: &Connection| -> i64 {
            db.query_row(
                "SELECT passed_second_step FROM sessions WHERE account_id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap()
        };
        db.execute(
            "INSERT INTO sessions (token_hash, account_id, created_at, last_seen_at, expires_at, passed_second_step)
             VALUES (x'00', 1, 1, 1, 9999999999, 1)",
            [],
        )
        .unwrap();
        crate::auth::service::downgrade_without_second_step(&db, 1).unwrap();
        assert_eq!(passed(&db), 1, "a passkey for this address is left");
        db.execute("DELETE FROM passkeys WHERE credential_id = 'a1'", [])
            .unwrap();
        db.execute(
            "INSERT INTO second_steps (account_id, secret_sealed, confirmed_at, created_at)
             VALUES (1, x'00', 5, 5)",
            [],
        )
        .unwrap();
        crate::auth::service::downgrade_without_second_step(&db, 1).unwrap();
        assert_eq!(passed(&db), 1, "a confirmed code is left");
        db.execute("UPDATE second_steps SET confirmed_at = NULL", [])
            .unwrap();
        crate::auth::service::downgrade_without_second_step(&db, 1).unwrap();
        assert_eq!(
            passed(&db),
            0,
            "only a passkey for another address and an unconfirmed code: none"
        );
    }

    #[test]
    fn passkey_names_are_cleaned() {
        assert_eq!(clean_name("  My\u{202E}phone\u{7}  "), "Myphone");
        assert_eq!(
            clean_name("\u{7} \u{7}"),
            "",
            "nothing left but a space: no name"
        );
        assert_eq!(clean_name(&"x".repeat(100)).len(), MAX_NAME);
    }

    #[test]
    fn real_options_have_the_same_fields_as_made_up_ones() {
        // What webauthn-rs makes for registration, to compare field names
        // with the sign-in options a browser gets (both read by the same
        // script).
        let webauthn = webauthn("example.test").unwrap();
        let (creation, _) = webauthn
            .start_passkey_registration(Uuid::nil(), "alice", "alice", None)
            .unwrap();
        let creation = serde_json::to_value(&creation).unwrap();
        assert_eq!(creation["publicKey"]["rp"]["id"], "example.test");
        assert_eq!(
            creation["publicKey"]["authenticatorSelection"]["userVerification"],
            "required"
        );
    }

    #[test]
    fn new_passkeys_are_asked_to_be_discoverable() {
        let webauthn = webauthn("example.test").unwrap();
        let (creation, _) = webauthn
            .start_passkey_registration(Uuid::nil(), "alice", "alice", None)
            .unwrap();
        let sent: serde_json::Value =
            serde_json::from_str(&discoverable_preferred(&creation).unwrap()).unwrap();
        let selection = &sent["publicKey"]["authenticatorSelection"];
        assert_eq!(selection["residentKey"], "preferred");
        // The rest is as the library made it.
        assert_eq!(selection["userVerification"], "required");
        assert_eq!(sent["publicKey"]["rp"]["id"], "example.test");
    }

    /// The ceremony token and options of a start, if it gave options.
    fn options_of(started: Started) -> Option<(String, String)> {
        match started {
            Started::Options { ceremony, options } => Some((ceremony, options)),
            _ => None,
        }
    }

    fn ceremonies_for_autofill(db: &Connection, address: &str) -> i64 {
        db.query_row(
            "SELECT COUNT(*) FROM passkey_ceremonies
              WHERE kind = 'sign_in' AND account_id IS NULL AND state != '' AND from_address = ?1",
            [address],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn autofill_options_name_nobody_and_old_pages_make_room_for_new_ones() {
        let db = db();
        let from: IpAddr = "203.0.113.9".parse().unwrap();
        // Not online: no passkeys, and nothing is kept.
        assert_eq!(start_any(&db, from, 100).unwrap(), Started::NotOnline);
        go_online(&db, "example.test");
        let (first, options) = options_of(start_any(&db, from, 100).unwrap()).unwrap();
        let options: serde_json::Value = serde_json::from_str(&options).unwrap();
        // Nobody is named: no list of passkeys to choose from.
        let allowed = &options["publicKey"]["allowCredentials"];
        assert!(
            allowed.is_null() || allowed.as_array().is_some_and(Vec::is_empty),
            "{allowed}"
        );
        assert_eq!(options["publicKey"]["rpId"], "example.test");
        assert_eq!(options["publicKey"]["userVerification"], "required");
        assert!(options["publicKey"]["challenge"].is_string());
        // A second person at the same address opens the page: the first
        // page's ceremony is still there, and still its own.
        let (second, _) = options_of(start_any(&db, from, 101).unwrap()).unwrap();
        assert_ne!(first, second);
        assert_eq!(ceremonies_for_autofill(&db, "203.0.113.9"), 2);
        assert!(
            take_ceremony(&db, &first, "sign_in", 102)
                .unwrap()
                .is_some()
        );
        // Reloading many times keeps only the newest few, so the address's
        // room for typed-name sign-ins is never used up.
        for _ in 0..(OPEN_PER_ADDRESS * 5) {
            assert!(matches!(
                start_any(&db, from, 103).unwrap(),
                Started::Options { .. }
            ));
        }
        assert_eq!(
            ceremonies_for_autofill(&db, "203.0.113.9"),
            AUTOFILL_PER_ADDRESS
        );
        assert!(room_for_ceremony(&db, "203.0.113.9", 103).unwrap());
        for _ in 0..(OPEN_PER_ADDRESS - AUTOFILL_PER_ADDRESS - 1) {
            store_ceremony(
                &db,
                "sign_in",
                None,
                None,
                "",
                "example.test",
                (Some("name:x"), "203.0.113.9"),
                103,
            )
            .unwrap();
        }
        assert!(
            room_for_ceremony(&db, "203.0.113.9", 103).unwrap(),
            "typed-name sign-ins still have their share"
        );
        // The oldest page is the one that went.
        assert_eq!(
            finish_any(&db, &second, "{}", from, 104).unwrap(),
            LoginOutcome::WrongUsernameOrPassword
        );
        // Another address has its own.
        let elsewhere: IpAddr = "198.51.100.4".parse().unwrap();
        assert!(matches!(
            start_any(&db, elsewhere, 100).unwrap(),
            Started::Options { .. }
        ));
        assert_eq!(ceremonies_for_autofill(&db, "198.51.100.4"), 1);
        assert_eq!(
            ceremonies_for_autofill(&db, "203.0.113.9"),
            AUTOFILL_PER_ADDRESS
        );
    }

    #[test]
    fn an_autofill_answer_that_does_not_check_out_has_the_one_answer() {
        let db = db();
        go_online(&db, "example.test");
        db.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at)
               VALUES (2, 'Robin', 'robin', 'x', 'member', 1);",
        )
        .unwrap();
        let from: IpAddr = "203.0.113.9".parse().unwrap();
        let refused = LoginOutcome::WrongUsernameOrPassword;
        // Not a passkey's answer at all, and then the same ceremony again
        // (a ceremony is used once).
        let (ceremony, _) = options_of(start_any(&db, from, 100).unwrap()).unwrap();
        assert_eq!(
            finish_any(&db, &ceremony, "not json", from, 101).unwrap(),
            refused
        );
        assert_eq!(ceremonies_for_autofill(&db, "203.0.113.9"), 0);
        assert_eq!(
            finish_any(&db, &ceremony, "{}", from, 102).unwrap(),
            refused
        );
        // A token nobody has.
        assert_eq!(
            finish_any(&db, "no such ceremony", "{}", from, 103).unwrap(),
            refused
        );
        // The made-up ceremony of a name without passkeys (no state) can't be
        // finished this way, and neither can one made for a named account.
        let decoy = store_ceremony(
            &db,
            "sign_in",
            None,
            None,
            "",
            "example.test",
            (None, "x"),
            100,
        )
        .unwrap();
        assert_eq!(finish_any(&db, &decoy, "{}", from, 104).unwrap(), refused);
        let named = store_ceremony(
            &db,
            "sign_in",
            Some(AccountId::new(2)),
            None,
            "{}",
            "example.test",
            (Some("name:robin"), "x"),
            100,
        )
        .unwrap();
        assert_eq!(finish_any(&db, &named, "{}", from, 105).unwrap(), refused);
        // No session came of any of it, and a wrong try counted against the address.
        let sessions: i64 = db
            .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))
            .unwrap();
        assert_eq!(sessions, 0);
        let lines: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM activity WHERE event = 'sign_in_failed_unknown_name'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(lines >= 3, "{lines}");
    }

    #[test]
    fn an_autofill_ceremony_names_no_account_and_holds_a_state() {
        // No account: the typed-name finish refuses such a ceremony (it
        // has nobody to check), so its token is no way in there.
        let db = db();
        go_online(&db, "example.test");
        let from: IpAddr = "203.0.113.9".parse().unwrap();
        let (ceremony, _) = options_of(start_any(&db, from, 100).unwrap()).unwrap();
        let taken = take_ceremony(&db, &ceremony, "sign_in", 101)
            .unwrap()
            .unwrap();
        assert!(taken.account.is_none());
        assert!(!taken.state.is_empty());
    }
}
