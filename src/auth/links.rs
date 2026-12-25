//! Ways into an account (roadmap step 19, f57): one person reaches the same
//! Bottleship account with a password, Jellyfin, Plex and any sign-in service.
//!
//! Linking is never automatic: the person proves the account is theirs
//! (their Bottleship password, or, with none, a sign-in in the last 10 minutes)
//! and proves the other side by signing in there. The last way in can never
//! be removed. And signing in through a sign-in service (f56) finds the
//! account by the service's lasting id for the person, never by name or
//! email.

use std::net::IpAddr;

use rusqlite::Connection;

use super::activity::{self, Event, Record};
use super::external::{
    Service, account_for, add_link, is_no_password, make_account, provider_key, sign_in_account,
};
use super::service::{
    Auth, AuthError, LoginOutcome, SpacesAllowed, account_row_by_id, address_wait, charge_failures,
    check_code, check_username, name_taken, refund_failures,
};
use super::{AccountId, UserSession, limits, password, secrets};
use crate::jellyfin::{self, Jellyfin, JellyfinError};
use crate::oidc::Finished;
use crate::plex::{self, Plex, PlexError, Purpose};

/// How recent a sign-in must be to count as proof, for an account with no
/// Bottleship password.
pub const FRESH_SIGN_IN_SECONDS: i64 = 10 * 60;

/// The longest an admin who keeps working goes without being asked for the
/// password again (#636).
pub const CONFIRMED_AT_MOST_SECONDS: i64 = 60 * 60;

/// Whether the session's last sign-in or password still counts: under an hour
/// old, and no 10 minutes without an admin action since. `?1` is now.
const STILL_CONFIRMED: &str = "?1 - max(created_at, coalesce(confirmed_at, 0)) < ?3
     AND ?1 - max(created_at, coalesce(confirmed_at, 0), coalesce(admin_acted_at, 0)) < ?4";

/// What signing in through a sign-in service came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderLogin {
    Login(LoginOutcome),
    /// Nobody here is linked to this person, and the service doesn't make
    /// accounts for new people.
    NotLinked,
    /// New people are allowed, but only with a confirmed email at certain
    /// domains, and this person's isn't one.
    NotAllowed,
    /// A Bottleship account already has this name: never linked by name.
    NameTaken,
    /// The service gave no usable name.
    BadName,
}

/// A way into an account besides its Bottleship password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WayIn {
    /// `jellyfin`, `plex` or `provider:<id>`.
    pub service: String,
    pub added_at: i64,
}

/// Every way into an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ways {
    pub has_password: bool,
    pub links: Vec<WayIn>,
    /// Passkeys usable now (step 39): online, for Bottleship's own address.
    pub passkeys: usize,
}

impl Ways {
    pub fn count(&self) -> usize {
        self.links.len() + usize::from(self.has_password) + self.passkeys
    }

    pub fn has(&self, service: &str) -> bool {
        self.links.iter().any(|way| way.service == service)
    }
}

/// Whether the person proved the account is theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    Proved,
    WrongPassword,
    TooManyTries {
        wait_seconds: i64,
    },
    /// No Bottleship password, and the last sign-in is over 10 minutes old.
    SignInAgain,
}

/// What a two-factor code typed before a high-risk change came to (#514).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeProof {
    Proved,
    WrongCode,
    TooManyTries { wait_seconds: i64 },
}

/// How long a passkey counts for the high-risk change it was used for: long
/// enough for the form to be sent again, no longer.
pub const PASSKEY_PROOF_SECONDS: i64 = 30;

/// What adding a way in came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkOutcome {
    Linked,
    /// Already a way into this account.
    AlreadyYours,
    /// That person at that service already reaches another account.
    TakenByOther,
    /// The account was deleted meanwhile.
    Gone,
}

/// What removing a way in came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlinkOutcome {
    Removed,
    /// It is the only way in left.
    LastWay,
    NotFound,
}

/// What setting a first Bottleship password came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirstPassword {
    Set,
    Refused(password::PasswordRefused),
    /// The account already has one: changed with the usual form.
    HasOne,
    SignInAgain,
}

/// What adding Jellyfin to an account came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JellyfinLink {
    Done(LinkOutcome),
    WrongPassword,
    TooManyTries { wait_seconds: i64 },
    Unreachable,
    NotConnected,
}

/// What finishing adding Plex to an account came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlexLink {
    Done(LinkOutcome),
    Waiting { code: String },
    NothingWaiting,
    Unreachable,
}

pub(super) fn ways_of(db: &Connection, account: AccountId) -> rusqlite::Result<Option<Ways>> {
    let Some(row) = account_row_by_id(db, account)? else {
        return Ok(None);
    };
    let links = db
        .prepare(
            "SELECT service, added_at FROM account_logins WHERE account_id = ?1
             ORDER BY added_at, service",
        )?
        .query_map([account.get()], |row| {
            Ok(WayIn {
                service: row.get(0)?,
                added_at: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    // Only passkeys usable now: online, for Bottleship's own address.
    let passkeys: i64 = db.query_row(
        "SELECT count(*) FROM passkeys WHERE account_id = ?1
            AND domain = (SELECT value FROM settings WHERE key = 'caddy_domain')
            AND (SELECT value FROM settings WHERE key = 'exposure') = 'online'",
        [account.get()],
        |row| row.get(0),
    )?;
    Ok(Some(Ways {
        has_password: !is_no_password(&row.password_hash),
        links,
        passkeys: usize::try_from(passkeys).unwrap_or(0),
    }))
}

fn signed_in_lately(
    db: &Connection,
    account: AccountId,
    token: &str,
    now: i64,
) -> rusqlite::Result<bool> {
    let made: Option<i64> = rusqlite::OptionalExtension::optional(db.query_row(
        "SELECT created_at FROM sessions WHERE account_id = ?1 AND token_hash = ?2",
        (account.get(), secrets::fingerprint(token)),
        |row| row.get(0),
    ))?;
    Ok(made.is_some_and(|made| now - made < FRESH_SIGN_IN_SECONDS))
}

/// Links `service`/`subject` to `account`, if that person isn't linked to
/// another account. Logged.
fn link(
    db: &Connection,
    account: AccountId,
    service: &str,
    subject: &str,
    from: IpAddr,
    now: i64,
) -> rusqlite::Result<LinkOutcome> {
    // An account whose access has ended links nothing, even when the request
    // started before the end passed (#315): "gone" sends them to sign in.
    if account_row_by_id(db, account)?.is_none()
        || super::access_ends::access_ended(db, account, now)?
    {
        return Ok(LinkOutcome::Gone);
    }
    match account_for(db, service, subject)? {
        Some(existing) if existing == account => return Ok(LinkOutcome::AlreadyYours),
        Some(_) => return Ok(LinkOutcome::TakenByOther),
        None => {}
    }
    // One way in per service per account: replacing it is remove, then add.
    let has_one: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM account_logins WHERE account_id = ?1 AND service = ?2)",
        (account.get(), service),
        |row| row.get(0),
    )?;
    if has_one {
        return Ok(LinkOutcome::AlreadyYours);
    }
    add_link(db, service, subject, account, now)?;
    activity::record(
        db,
        now,
        Record::new(Event::LoginAdded, Some(account), Some(from)).change("", service),
    )?;
    Ok(LinkOutcome::Linked)
}

impl Auth {
    /// Signs in a person a sign-in service vouched for (f56). Their account
    /// is found by the service's id for them; made at the first sign-in only
    /// if the admin allowed new people from this service.
    pub async fn finish_provider_login(
        &self,
        finished: &Finished,
        from: IpAddr,
        now: i64,
    ) -> Result<ProviderLogin, AuthError> {
        let finished = finished.clone();
        self.run(move |db, _| {
            let service = provider_key(finished.provider.id);
            let subject = &finished.person.subject;
            let id = match account_for(db, &service, subject)? {
                Some(id) => id,
                None => {
                    let provider = &finished.provider;
                    if !provider.new_people {
                        return Ok(ProviderLogin::NotLinked);
                    }
                    let email = finished.person.confirmed_email.as_deref();
                    if !provider.email_domains.is_empty() {
                        let domain = email
                            .and_then(|email| email.rsplit_once('@'))
                            .map(|(_, domain)| domain.to_ascii_lowercase());
                        let listed = domain.is_some_and(|domain| {
                            provider
                                .email_domains
                                .iter()
                                .any(|allowed| allowed.eq_ignore_ascii_case(&domain))
                        });
                        if !listed {
                            return Ok(ProviderLogin::NotAllowed);
                        }
                    }
                    let name = finished
                        .person
                        .username
                        .clone()
                        .or_else(|| {
                            email
                                .and_then(|email| email.split_once('@'))
                                .map(|(name, _)| name.to_string())
                        })
                        .unwrap_or_default();
                    if check_username(&name, SpacesAllowed::No).is_err() {
                        return Ok(ProviderLogin::BadName);
                    }
                    if name_taken(db, &name)? {
                        return Ok(ProviderLogin::NameTaken);
                    }
                    make_account(
                        db,
                        Service::Provider,
                        &service,
                        subject,
                        &name,
                        Some(from),
                        now,
                    )?
                }
            };
            Ok(ProviderLogin::Login(sign_in_account(db, id, from, now)?))
        })
        .await
    }

    /// The account's email address, only if it is confirmed: for telling
    /// the person a way in was added or removed.
    pub async fn confirmed_email_of(
        &self,
        account: AccountId,
    ) -> Result<Option<String>, AuthError> {
        self.read(move |db, _| {
            Ok(rusqlite::OptionalExtension::optional(db.query_row(
                "SELECT email FROM accounts WHERE id = ?1 AND email_confirmed = 1
                 AND email IS NOT NULL",
                [account.get()],
                |row| row.get::<_, String>(0),
            ))?)
        })
        .await
    }

    /// The account's ways in, for its account page.
    pub async fn ways_in(&self, who: &UserSession) -> Result<Ways, AuthError> {
        let id = who.account_id();
        self.read(move |db, _| {
            Ok(ways_of(db, id)?.unwrap_or(Ways {
                has_password: false,
                links: Vec::new(),
                passkeys: 0,
            }))
        })
        .await
    }

    /// Before a way in is added or removed: the person's Bottleship password, or,
    /// with none, a sign-in in the last 10 minutes. Wrong passwords count
    /// against the guessing limits.
    pub async fn prove_it_is_you(
        &self,
        who: &UserSession,
        token: &str,
        typed: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<Proof, AuthError> {
        self.prove_account(who.account_id(), token, typed, from, now)
            .await
    }

    /// Whether this browser signed in or confirmed its password lately: no
    /// need to ask again before a major admin change (2026-11-16, issue #14).
    /// It counts for 10 minutes after the last admin action, an hour at most
    /// (#636).
    pub async fn confirmed_lately(&self, token: &str, now: i64) -> Result<bool, AuthError> {
        let hash = secrets::fingerprint(token);
        self.read(move |db, _| {
            Ok(db.query_row(
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM sessions
                                    WHERE token_hash = ?2 AND {STILL_CONFIRMED})"
                ),
                (now, &hash, CONFIRMED_AT_MOST_SECONDS, FRESH_SIGN_IN_SECONDS),
                |row| row.get(0),
            )?)
        })
        .await
    }

    /// An admin sent a form: the 10 minutes start again. Only while they
    /// still run: once over, no action brings them back, only the password.
    pub async fn note_admin_action(&self, token: &str, now: i64) -> Result<(), AuthError> {
        let hash = secrets::fingerprint(token);
        self.run(move |db, _| {
            db.execute(
                &format!(
                    "UPDATE sessions SET admin_acted_at = ?1
                     WHERE token_hash = ?2 AND {STILL_CONFIRMED}"
                ),
                (now, &hash, CONFIRMED_AT_MOST_SECONDS, FRESH_SIGN_IN_SECONDS),
            )?;
            Ok(())
        })
        .await
    }

    /// Asks for the password again before a major admin change: the same
    /// proof as for ways in (wrong passwords count as wrong tries). If it
    /// is right, this browser counts as confirmed ([`Auth::confirmed_lately`]).
    pub async fn confirm_it_is_you(
        &self,
        account: AccountId,
        token: &str,
        typed: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<Proof, AuthError> {
        let proof = self.prove_account(account, token, typed, from, now).await?;
        if proof == Proof::Proved {
            let hash = secrets::fingerprint(token);
            self.run(move |db, _| {
                db.execute(
                    "UPDATE sessions SET confirmed_at = ?1 WHERE token_hash = ?2 AND account_id = ?3",
                    (now, &hash, account.get()),
                )?;
                Ok(())
            })
            .await?;
        }
        Ok(proof)
    }

    /// Whether this account has two-factor codes switched on.
    pub async fn has_codes(&self, account: AccountId) -> Result<bool, AuthError> {
        self.read(move |db, _| {
            Ok(db.query_row(
                "SELECT EXISTS (SELECT 1 FROM second_steps
                                WHERE account_id = ?1 AND confirmed_at IS NOT NULL)",
                [account.get()],
                |row| row.get(0),
            )?)
        })
        .await
    }

    /// Checks a two-factor code (or recovery code) before a high-risk change
    /// (#514). A code works once. Wrong ones share sign-in's count, so this
    /// is no second place to guess at.
    pub async fn confirm_with_code(
        &self,
        account: AccountId,
        typed: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<CodeProof, AuthError> {
        let typed = typed.to_string();
        self.run(move |db, key| {
            if let Some(wait_seconds) = address_wait(db, from, now)? {
                return Ok(CodeProof::TooManyTries { wait_seconds });
            }
            let subject = limits::code_subject(account.get());
            if let Some(wait_seconds) = limits::code_wait(db, &subject, now)? {
                return Ok(CodeProof::TooManyTries { wait_seconds });
            }
            if check_code(db, key, account, &typed, now, true)?.is_some() {
                limits::clear(db, &subject)?;
                return Ok(CodeProof::Proved);
            }
            for counted in [limits::address_subject(from), subject.clone()] {
                limits::record_aimed_failure(db, &counted, Some(account.get()), now)?;
            }
            let mut events = vec![Event::WrongCode];
            if limits::code_misses(db, &subject, now)? == limits::CODES_BEFORE_EMAIL {
                events.push(Event::CodeLimitReached);
            }
            for event in events {
                activity::record(db, now, Record::new(event, Some(account), Some(from)))?;
            }
            Ok(CodeProof::WrongCode)
        })
        .await
    }

    /// Whether this browser's sign-in passed a second step in the last 10
    /// minutes. For an account with passkeys and no codes, that was a passkey.
    pub async fn passkey_sign_in_lately(
        &self,
        account: AccountId,
        token: &str,
        now: i64,
    ) -> Result<bool, AuthError> {
        let hash = secrets::fingerprint(token);
        self.read(move |db, _| {
            Ok(db.query_row(
                "SELECT EXISTS (SELECT 1 FROM sessions
                                WHERE token_hash = ?1 AND account_id = ?2
                                  AND passed_second_step = 1 AND created_at > ?3)",
                (&hash, account.get(), now - FRESH_SIGN_IN_SECONDS),
                |row| row.get(0),
            )?)
        })
        .await
    }

    /// A passkey just confirmed it's them, for one high-risk change (#514).
    pub async fn note_passkey_proof(
        &self,
        account: AccountId,
        token: &str,
        now: i64,
    ) -> Result<(), AuthError> {
        let hash = secrets::fingerprint(token);
        self.run(move |db, _| {
            db.execute(
                "UPDATE sessions SET passkey_proof_at = ?1
                 WHERE token_hash = ?2 AND account_id = ?3",
                (now, &hash, account.get()),
            )?;
            Ok(())
        })
        .await
    }

    /// Uses up this browser's passkey proof for a high-risk change (#514):
    /// true once, and only within [`PASSKEY_PROOF_SECONDS`].
    pub async fn use_passkey_proof(
        &self,
        account: AccountId,
        token: &str,
        now: i64,
    ) -> Result<bool, AuthError> {
        let hash = secrets::fingerprint(token);
        self.run(move |db, _| {
            let used = db.execute(
                "UPDATE sessions SET passkey_proof_at = NULL
                 WHERE token_hash = ?1 AND account_id = ?2 AND passkey_proof_at > ?3",
                (&hash, account.get(), now - PASSKEY_PROOF_SECONDS),
            )?;
            Ok(used == 1)
        })
        .await
    }

    async fn prove_account(
        &self,
        id: AccountId,
        token: &str,
        typed: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<Proof, AuthError> {
        enum Before {
            Done(Proof),
            Check(String, [i64; 2]),
        }
        let token = token.to_string();
        let before = self
            .run(move |db, _| {
                let Some(row) = account_row_by_id(db, id)? else {
                    return Ok(Before::Done(Proof::WrongPassword));
                };
                if is_no_password(&row.password_hash) {
                    return Ok(Before::Done(if signed_in_lately(db, id, &token, now)? {
                        Proof::Proved
                    } else {
                        Proof::SignInAgain
                    }));
                }
                if let Some(wait_seconds) = address_wait(db, from, now)? {
                    return Ok(Before::Done(Proof::TooManyTries { wait_seconds }));
                }
                Ok(Before::Check(
                    row.password_hash,
                    charge_failures(db, id, from, now)?,
                ))
            })
            .await?;
        let (stored, charged) = match before {
            Before::Done(proof) => return Ok(proof),
            Before::Check(stored, charged) => (stored, charged),
        };
        let typed = typed.to_string();
        let matches = self
            .hash_work(move || password::password_matches(&stored, &typed))
            .await?;
        if !matches {
            return Ok(Proof::WrongPassword);
        }
        self.run(move |db, _| Ok(refund_failures(db, charged)?))
            .await?;
        Ok(Proof::Proved)
    }

    /// Adds a way in that the person proved at the service just now (the
    /// caller made sure the account is theirs first).
    pub async fn add_way_in(
        &self,
        account: AccountId,
        service: &str,
        subject: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<LinkOutcome, AuthError> {
        let (service, subject) = (service.to_string(), subject.to_string());
        self.run(move |db, _| Ok(link(db, account, &service, &subject, from, now)?))
            .await
    }

    /// Removes a way in, never the last. The caller checked the proof.
    pub async fn remove_way_in(
        &self,
        who: &UserSession,
        service: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<UnlinkOutcome, AuthError> {
        let id = who.account_id();
        let service = service.to_string();
        self.run(move |db, _| {
            let Some(ways) = ways_of(db, id)? else {
                return Ok(UnlinkOutcome::NotFound);
            };
            if !ways.has(&service) {
                return Ok(UnlinkOutcome::NotFound);
            }
            if ways.count() <= 1 {
                return Ok(UnlinkOutcome::LastWay);
            }
            db.execute(
                "DELETE FROM account_logins WHERE account_id = ?1 AND service = ?2",
                (id.get(), &service),
            )?;
            activity::record(
                db,
                now,
                Record::new(Event::LoginRemoved, Some(id), Some(from)).change(&service, ""),
            )?;
            Ok(UnlinkOutcome::Removed)
        })
        .await
    }

    /// Gives an account made from another service its first Bottleship password.
    /// Proof: a sign-in in the last 10 minutes (there is no password to
    /// type). Other browsers are signed out, as for a password change.
    pub async fn set_first_password(
        &self,
        who: &UserSession,
        token: &str,
        new: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<FirstPassword, AuthError> {
        let id = who.account_id();
        let check_token = token.to_string();
        let new_for_rules = new.to_string();
        let before = self
            .read(move |db, _| {
                let Some(row) = account_row_by_id(db, id)? else {
                    return Ok(Some(FirstPassword::SignInAgain));
                };
                if !is_no_password(&row.password_hash) {
                    return Ok(Some(FirstPassword::HasOne));
                }
                if !signed_in_lately(db, id, &check_token, now)? {
                    return Ok(Some(FirstPassword::SignInAgain));
                }
                if let Err(refused) = password::check_new_password(&row.username, &new_for_rules) {
                    return Ok(Some(FirstPassword::Refused(refused)));
                }
                Ok(None)
            })
            .await?;
        if let Some(outcome) = before {
            return Ok(outcome);
        }
        let new = new.to_string();
        let hash = self
            .hash_work(move || password::hash_password(&new))
            .await??;
        let keep = secrets::fingerprint(token);
        self.run(move |db, _| {
            let changed = db.execute(
                "UPDATE accounts SET password_hash = ?1, must_change_password = 0
                 WHERE id = ?2 AND password_hash LIKE '!from-%'",
                (&hash, id.get()),
            )?;
            if changed == 0 {
                return Ok(FirstPassword::HasOne);
            }
            db.execute(
                "DELETE FROM sessions WHERE account_id = ?1 AND token_hash != ?2",
                (id.get(), &keep),
            )?;
            activity::record(
                db,
                now,
                Record::new(Event::PasswordSet, Some(id), Some(from)),
            )?;
            Ok(FirstPassword::Set)
        })
        .await
    }

    /// Adds Jellyfin to a signed-in person's account: Jellyfin checks the
    /// name and password typed. Wrong ones count against the guessing
    /// limits.
    pub async fn link_jellyfin(
        &self,
        who: &UserSession,
        jellyfin: &Jellyfin,
        username: &str,
        typed: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<JellyfinLink, AuthError> {
        let Ok(Some((address, _))) = jellyfin.connection().await else {
            return Ok(JellyfinLink::NotConnected);
        };
        let id = who.account_id();
        let charged = self
            .run(move |db, _| {
                if let Some(wait_seconds) = address_wait(db, from, now)? {
                    return Ok(Err(wait_seconds));
                }
                Ok(Ok(charge_failures(db, id, from, now)?))
            })
            .await?;
        let charged = match charged {
            Err(wait_seconds) => return Ok(JellyfinLink::TooManyTries { wait_seconds }),
            Ok(charged) => charged,
        };
        let user = match jellyfin::authenticate(&address, username.trim(), typed).await {
            Ok(user) => user,
            Err(JellyfinError::WrongPassword) => return Ok(JellyfinLink::WrongPassword),
            Err(_) => {
                self.run(move |db, _| Ok(refund_failures(db, charged)?))
                    .await?;
                return Ok(JellyfinLink::Unreachable);
            }
        };
        if user.disabled {
            return Ok(JellyfinLink::WrongPassword);
        }
        self.run(move |db, _| {
            refund_failures(db, charged)?;
            limits::clear(db, &limits::account_subject(id.get()))?;
            Ok(JellyfinLink::Done(link(
                db,
                id,
                Service::Jellyfin.key(),
                &user.id,
                from,
                now,
            )?))
        })
        .await
    }

    /// Finishes adding Plex to a signed-in person's account: the PIN this
    /// browser started for it (for this account) was approved on Plex's page.
    pub async fn finish_plex_link(
        &self,
        who: &UserSession,
        plex: &Plex,
        browser_token: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<PlexLink, AuthError> {
        let id = who.account_id();
        let waiting = match plex.waiting(browser_token, Purpose::Link, now).await {
            Ok(Some(waiting)) if waiting.account_id == Some(id.get()) => waiting,
            Ok(_) => return Ok(PlexLink::NothingWaiting),
            Err(error) => {
                plex::log_failure(&error);
                return Err(AuthError::Interrupted);
            }
        };
        let token = match plex.approved_token(&waiting).await {
            Ok(Some(token)) => token,
            Ok(None) => return Ok(PlexLink::Waiting { code: waiting.code }),
            Err(PlexError::Db(_)) => return Err(AuthError::Interrupted),
            Err(error) => {
                plex::log_failure(&error);
                return Ok(PlexLink::Unreachable);
            }
        };
        // Used up; only the request that used it up goes on (#134).
        match plex.drop_pin(browser_token).await {
            Ok(true) => {}
            Ok(false) => return Ok(PlexLink::NothingWaiting),
            Err(error) => {
                plex::log_failure(&error);
                return Err(AuthError::Interrupted);
            }
        }
        let user = match plex.who(&token).await {
            Ok(user) => user,
            Err(error) => {
                plex::log_failure(&error);
                return Ok(PlexLink::Unreachable);
            }
        };
        let subject = user.id.to_string();
        self.run(move |db, _| {
            Ok(PlexLink::Done(link(
                db,
                id,
                Service::Plex.key(),
                &subject,
                from,
                now,
            )?))
        })
        .await
    }
}
