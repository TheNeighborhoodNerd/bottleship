//! Signing in with another service (roadmap step 17: Jellyfin, step 18:
//! Plex; they share everything here that isn't about asking the service).
//!
//! The service checks the person; Bottleship trusts its answer. The account is
//! found by the service's own id for the person, never by name (f57: linking
//! is never automatic), and made the first time if there is none (J1, X),
//! always as a User (J3, X). From there it is an ordinary sign-in: the same
//! guessing limits, and two-factor for admins as usual.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use rusqlite::{Connection, OptionalExtension};

use super::activity::{self, Event, Record};
use super::limits::{self, address_subject};
use super::service::{
    Auth, AuthError, LoginOutcome, account_by_id, address_wait, check_username, end_all_sessions,
    insert_account, name_subject, name_taken, read_exposure, store_pending, store_session,
    username_key,
};
use super::{AccountId, AfterPassword, PasswordChecked, Role, directory::Rank};
use crate::jellyfin::{self, Jellyfin, JellyfinError};
use crate::plex::{self, Plex, PlexError, Purpose};

/// Tries one address may have waiting on another service's answer at once.
/// Each is counted before the service answers and given back if right, so
/// this stays below the per-address limit (5): right passwords sent together
/// (a household behind one address) wait their turn instead of being refused
/// as guesses while the first are still out (#35). Per address, not for
/// everyone, so a slow service from one address can't hold up the rest.
const ASKING_PER_ADDRESS: usize = 3;

/// The places, per address. An address's entry goes once nobody holds or
/// waits for one of its places.
#[derive(Clone, Default)]
pub(super) struct Asking(Arc<Mutex<HashMap<IpAddr, Arc<Semaphore>>>>);

/// One try's place in its address's queue, held until the try is settled.
pub(super) struct AskingPlace {
    permit: Option<OwnedSemaphorePermit>,
    from: IpAddr,
    asking: Asking,
}

impl Asking {
    async fn place(&self, from: IpAddr) -> Result<AskingPlace, AuthError> {
        let gate = {
            let mut places = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(
                places
                    .entry(from)
                    .or_insert_with(|| Arc::new(Semaphore::new(ASKING_PER_ADDRESS))),
            )
        };
        let permit = gate
            .acquire_owned()
            .await
            .map_err(|_| AuthError::Interrupted)?;
        Ok(AskingPlace {
            permit: Some(permit),
            from,
            asking: self.clone(),
        })
    }
}

impl Drop for AskingPlace {
    fn drop(&mut self) {
        drop(self.permit.take());
        let mut places = self.asking.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Only the map's own handle left: nobody holds or waits for a place.
        if places
            .get(&self.from)
            .is_some_and(|gate| Arc::strong_count(gate) == 1)
        {
            places.remove(&self.from);
        }
    }
}

/// The services people can sign in with instead of a Bottleship password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Jellyfin,
    Plex,
    /// A sign-in service speaking OpenID Connect (step 19).
    Provider,
}

impl Service {
    /// The `account_logins.service` text for Jellyfin and Plex. A sign-in
    /// service's is `provider:<id>` ([`provider_key`]).
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Jellyfin => "jellyfin",
            Self::Plex => "plex",
            Self::Provider => "provider",
        }
    }

    /// A stored "password" no password can ever match: an account made
    /// from a service has no Bottleship password, so Bottleship's own form can't sign it
    /// in (J10), until the person sets one on their account page (step 19).
    pub(super) fn no_password(self) -> &'static str {
        match self {
            Self::Jellyfin => "!from-jellyfin",
            Self::Plex => "!from-plex",
            Self::Provider => "!from-provider",
        }
    }

    /// The service's name, as the logs and the command line say it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Jellyfin => "Jellyfin",
            Self::Plex => "Plex",
            Self::Provider => "another sign-in service",
        }
    }

    fn from_marker(stored: &str) -> Option<Self> {
        [Self::Jellyfin, Self::Plex, Self::Provider]
            .into_iter()
            .find(|service| service.no_password() == stored)
    }
}

/// The `account_logins.service` text for a sign-in service.
pub(super) fn provider_key(provider: i64) -> String {
    format!("provider:{provider}")
}

/// Whether a stored password is one of the "no Bottleship password" markers.
pub(super) fn is_no_password(stored: &str) -> bool {
    Service::from_marker(stored).is_some()
}

/// SQL giving the service an account with no Bottleship password came from, as
/// the marker [`service_from_sql`] reads, or NULL. `alias` is the accounts
/// table's name in the query.
pub(super) fn service_sql(alias: &str) -> String {
    format!("CASE WHEN {alias}.password_hash LIKE '!from-%' THEN {alias}.password_hash END")
}

pub(super) fn service_from_sql(text: Option<String>) -> Option<Service> {
    text.as_deref().and_then(Service::from_marker)
}

/// The service this account signs in with if it has no Bottleship password (it
/// was made from that service, and no password was set since).
pub(super) fn service_of(db: &Connection, account: AccountId) -> rusqlite::Result<Option<Service>> {
    Ok(db
        .prepare("SELECT password_hash FROM accounts WHERE id = ?1")?
        .query_row([account.get()], |row| row.get::<_, String>(0))
        .optional()?
        .as_deref()
        .and_then(Service::from_marker))
}

/// A person as a service describes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Person {
    /// The service's own id, as text.
    pub id: String,
    pub name: String,
    pub disabled: bool,
}

/// What came of linking a person from a service to an account.
enum Linked {
    Login(LoginOutcome),
    NameTaken,
    BadName,
}

/// What signing in with Jellyfin came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JellyfinLogin {
    /// As for Bottleship's own form: signed in, a code needed, too many tries, or
    /// a wrong name or password.
    Login(LoginOutcome),
    /// A Bottleship account that isn't from Jellyfin already has this name: never
    /// linked by name (J5). An admin sorts it out.
    NameTaken,
    /// Jellyfin didn't answer (or isn't Jellyfin). Not counted as a wrong try.
    Unreachable,
    /// Jellyfin's name for them breaks Bottleship's rules (spaces, invisible
    /// characters, too long): no account is made, so no look-alike names.
    BadName,
    /// No Jellyfin is connected.
    NotConnected,
}

impl Auth {
    /// "Sign in with Jellyfin" (f53).
    pub async fn start_jellyfin_login(
        &self,
        jellyfin: &Jellyfin,
        username: &str,
        password: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<JellyfinLogin, AuthError> {
        let Ok(Some((address, _))) = jellyfin.connection().await else {
            return Ok(JellyfinLogin::NotConnected);
        };
        // A try is counted before Jellyfin is asked, against the address and
        // the name typed (as for Bottleship's own form, so many addresses can't
        // guess at one person), and given back if it was right or Jellyfin
        // didn't answer.
        let name = name_subject(&username_key(username.trim()));
        // A waiting address is told at once, not queued first.
        if let Some(wait_seconds) = self
            .read(move |db, _| Ok(address_wait(db, from, now)?))
            .await?
        {
            return Ok(JellyfinLogin::Login(LoginOutcome::TooManyTries {
                wait_seconds,
            }));
        }
        // Held until the try is settled (given back, or left counted).
        let _place = self.asking.place(from).await?;
        let charged = self
            .run(move |db, _| {
                super::service::forget_old_rows(db, now)?;
                if let Some(wait) = address_wait(db, from, now)? {
                    return Ok(Err(wait));
                }
                if let Some(wait) =
                    limits::wait_needed(db, &name, limits::limits().per_account, now)?
                {
                    return Ok(Err(wait));
                }
                Ok(Ok([
                    limits::charge(db, &address_subject(from), None, now)?,
                    limits::charge(db, &name, None, now)?,
                ]))
            })
            .await?;
        let charged = match charged {
            Err(wait_seconds) => {
                return Ok(JellyfinLogin::Login(LoginOutcome::TooManyTries {
                    wait_seconds,
                }));
            }
            Ok(charged) => charged,
        };
        let user = match jellyfin::authenticate(&address, username.trim(), password).await {
            Ok(user) => user,
            Err(JellyfinError::WrongPassword) => {
                self.run(move |db, _| {
                    Ok(activity::record(
                        db,
                        now,
                        Record::new(Event::SignInFailedUnknownName, None, Some(from)),
                    )?)
                })
                .await?;
                return Ok(JellyfinLogin::Login(LoginOutcome::WrongUsernameOrPassword));
            }
            Err(_) => {
                self.run(move |db, _| Ok(refund(db, charged)?)).await?;
                return Ok(JellyfinLogin::Unreachable);
            }
        };
        let person = Person {
            id: user.id,
            name: user.name,
            disabled: user.disabled,
        };
        self.run(move |db, _| {
            refund(db, charged)?;
            Ok(
                match sign_in_person(db, Service::Jellyfin, &person, from, now)? {
                    Linked::Login(outcome) => JellyfinLogin::Login(outcome),
                    Linked::NameTaken => JellyfinLogin::NameTaken,
                    Linked::BadName => JellyfinLogin::BadName,
                },
            )
        })
        .await
    }
}

/// Signs a person from a service in: their account is found by the
/// service's id (never by name), or made the first time as a User. Then it
/// is an ordinary sign-in.
fn sign_in_person(
    db: &Connection,
    service: Service,
    person: &Person,
    from: IpAddr,
    now: i64,
) -> Result<Linked, AuthError> {
    let id = match account_for(db, service.key(), &person.id)? {
        Some(id) => id,
        None => {
            if check_username(&person.name).is_err() {
                return Ok(Linked::BadName);
            }
            if name_taken(db, &person.name)? {
                return Ok(Linked::NameTaken);
            }
            make_account(
                db,
                service,
                service.key(),
                &person.id,
                &person.name,
                Some(from),
                now,
            )?
        }
    };
    Ok(Linked::Login(sign_in_account(db, id, from, now)?))
}

/// Signs in an account a service vouched for: the same guessing limits as
/// Bottleship's own form, and two-factor for admins as usual.
pub(super) fn sign_in_account(
    db: &Connection,
    id: AccountId,
    from: IpAddr,
    now: i64,
) -> Result<LoginOutcome, AuthError> {
    // Only the address's wait (#498): a service vouched for this person, so
    // there is no password to guess, and wrong passwords typed at the
    // account by strangers must not keep them out.
    if let Some(wait_seconds) = address_wait(db, from, now)? {
        return Ok(LoginOutcome::TooManyTries { wait_seconds });
    }
    let Some(account) = account_by_id(db, id)? else {
        return Ok(LoginOutcome::WrongUsernameOrPassword);
    };
    let outcome = match PasswordChecked::for_account(account).next(read_exposure(db)?) {
        AfterPassword::Complete(done) => {
            limits::clear(db, &limits::account_subject(id.get()))?;
            // The service vouched for them; their time may still be up (#315).
            let Some(open) = super::access_ends::check(db, id, now)? else {
                super::access_ends::log_refused(db, id, from, now)?;
                return Ok(LoginOutcome::AccessEnded);
            };
            LoginOutcome::LoggedIn(store_session(db, done, open, from, now)?)
        }
        AfterPassword::CodeNeeded(waiting) => LoginOutcome::CodeNeeded {
            pending: store_pending(db, waiting.account_id(), "code", now)?,
        },
        AfterPassword::SetUpNeeded(setting_up) => LoginOutcome::SetUpNeeded {
            pending: store_pending(db, setting_up.account_id(), "set_up", now)?,
        },
        AfterPassword::PasskeyNeeded => LoginOutcome::PasskeyNeeded,
    };
    Ok(outcome)
}

fn refund(db: &Connection, charged: [i64; 2]) -> rusqlite::Result<()> {
    for row in charged {
        limits::refund(db, row)?;
    }
    Ok(())
}

/// The account linked to this person at this service, if any.
pub(super) fn account_for(
    db: &Connection,
    service: &str,
    external_id: &str,
) -> rusqlite::Result<Option<AccountId>> {
    db.prepare("SELECT account_id FROM account_logins WHERE service = ?1 AND subject = ?2")?
        .query_row([service, external_id], |row| row.get(0).map(AccountId::new))
        .optional()
}

/// Links a person at a service to an account. The caller has checked the
/// link is free.
pub(super) fn add_link(
    db: &Connection,
    service: &str,
    external_id: &str,
    account: AccountId,
    now: i64,
) -> rusqlite::Result<()> {
    db.prepare(
        "INSERT INTO account_logins (service, subject, account_id, added_at)
         VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute((service, external_id, account.get(), now))?;
    Ok(())
}

/// Makes a User account for a person from a service, linked by their id.
/// The name must already be known to be free.
pub(super) fn make_account(
    db: &Connection,
    service: Service,
    link: &str,
    external_id: &str,
    name: &str,
    from: Option<IpAddr>,
    now: i64,
) -> rusqlite::Result<AccountId> {
    let id = insert_account(
        db,
        name,
        service.no_password(),
        Role::Member,
        Rank::User.member_key(),
        now,
    )?;
    add_link(db, link, external_id, id, now)?;
    activity::record(
        db,
        now,
        Record::new(Event::AccountCreated, Some(id), from).subject(name),
    )?;
    Ok(id)
}

/// What importing a service's people did (f54, f55, J6). Names are sorted.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportReport {
    /// Made as Users, linked to their id at the service.
    pub added: Vec<String>,
    /// Already in Bottleship (linked earlier): left as they are.
    pub already: usize,
    /// A Bottleship account that isn't from the service has the name: never
    /// linked.
    pub name_taken: Vec<String>,
    /// Disabled at the service (Jellyfin only): not added (they couldn't
    /// sign in). Linked accounts that are disabled now are signed out.
    pub disabled: Vec<String>,
    /// The service's name for them breaks Bottleship's rules: not added.
    pub bad_name: Vec<String>,
    /// Bottleship accounts from the service whose person is gone (deleted at
    /// Jellyfin, or no longer shared with by Plex): kept, signed out, for an
    /// admin to delete if they want.
    pub gone: Vec<String>,
}

impl Auth {
    /// Imports Jellyfin's users (f54): adds the ones not in Bottleship yet, as
    /// Users. Changes nothing about accounts already there and deletes
    /// nothing; no password is copied, ever.
    pub async fn import_jellyfin(
        &self,
        who: &super::AdminSession,
        users: &[crate::jellyfin::JellyfinUser],
        from: IpAddr,
        now: i64,
    ) -> Result<ImportReport, AuthError> {
        let people = users
            .iter()
            .map(|user| Person {
                id: user.id.clone(),
                name: user.name.clone(),
                disabled: user.disabled,
            })
            .collect();
        self.import_people(who, Service::Jellyfin, people, from, now)
            .await
    }

    /// Imports the people a Plex server is shared with (f55): as for
    /// Jellyfin. Accounts from Plex that are no longer shared with are
    /// signed out and listed as gone.
    pub async fn import_plex(
        &self,
        who: &super::AdminSession,
        users: &[plex::PlexUser],
        from: IpAddr,
        now: i64,
    ) -> Result<ImportReport, AuthError> {
        let people = users
            .iter()
            .map(|user| Person {
                id: user.id.to_string(),
                name: user.username.clone(),
                disabled: false,
            })
            .collect();
        self.import_people(who, Service::Plex, people, from, now)
            .await
    }

    async fn import_people(
        &self,
        who: &super::AdminSession,
        service: Service,
        people: Vec<Person>,
        from: IpAddr,
        now: i64,
    ) -> Result<ImportReport, AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let mut report = ImportReport::default();
            for person in &people {
                if let Some(id) = account_for(db, service.key(), &person.id)? {
                    report.already += 1;
                    if person.disabled {
                        // Disabled at the service since: their browsers go too.
                        end_all_sessions(db, id.get())?;
                    }
                } else if person.disabled {
                    report.disabled.push(person.name.clone());
                } else if check_username(&person.name).is_err() {
                    report.bad_name.push(person.name.clone());
                } else if name_taken(db, &person.name)? {
                    report.name_taken.push(person.name.clone());
                } else {
                    make_account(
                        db,
                        service,
                        service.key(),
                        &person.id,
                        &person.name,
                        Some(from),
                        now,
                    )?;
                    report.added.push(person.name.clone());
                }
            }
            let known: Vec<&str> = people.iter().map(|person| person.id.as_str()).collect();
            let linked: Vec<(String, String)> = db
                .prepare(
                    "SELECT a.username, l.subject FROM account_logins l
                     JOIN accounts a ON a.id = l.account_id WHERE l.service = ?1",
                )?
                .query_map([service.key()], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let gone: Vec<(String, String)> = linked
                .into_iter()
                .filter(|(_, id)| !known.contains(&id.as_str()))
                .collect();
            for (_, external_id) in &gone {
                // Gone from the service: kept, but signed out everywhere.
                if let Some(id) = account_for(db, service.key(), external_id)? {
                    end_all_sessions(db, id.get())?;
                }
            }
            report.gone = gone.into_iter().map(|(name, _)| name).collect();
            for list in [
                &mut report.added,
                &mut report.name_taken,
                &mut report.disabled,
                &mut report.bad_name,
                &mut report.gone,
            ] {
                list.sort();
            }
            let counts = format!(
                "{} added, {} already here, {} not linked (name taken)",
                report.added.len(),
                report.already,
                report.name_taken.len()
            );
            let event = match service {
                Service::Jellyfin => Event::JellyfinImported,
                Service::Plex | Service::Provider => Event::PlexImported,
            };
            activity::record(
                db,
                now,
                Record::new(event, Some(actor), Some(from)).change("", &counts),
            )?;
            Ok(report)
        })
        .await
    }
}

/// What finishing a Plex sign-in came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlexLogin {
    /// Plex says yes: signed in, or a code needed, or too many tries.
    Login(LoginOutcome),
    /// Not approved on Plex's page yet. The code is for the link back to
    /// Plex's page.
    Waiting { code: String },
    /// This browser has no sign-in waiting (another browser started it, or
    /// it ran out of time): start again.
    NothingWaiting,
    /// The person is not someone the Plex server is shared with.
    NotShared,
    /// A Bottleship account that isn't from Plex already has this name: never
    /// linked by name. An admin sorts it out.
    NameTaken,
    /// Plex's name for them breaks Bottleship's rules.
    BadName,
    /// plex.tv didn't answer.
    Unreachable,
    /// Plex isn't connected.
    NotConnected,
}

/// How many Plex sign-ins one address may start in 15 minutes: so nobody
/// can make plex.tv refuse Bottleship by asking for endless PINs.
const PLEX_STARTS: crate::auth::Limit = crate::auth::Limit {
    tries: 20,
    within_seconds: 15 * 60,
};

impl Auth {
    /// Counts the start of a Plex sign-in against the address. `Some(wait)`
    /// is how many seconds to wait; nothing is counted then.
    pub async fn count_plex_start(&self, from: IpAddr, now: i64) -> Result<Option<i64>, AuthError> {
        self.count_plex("plex-start", from, now, PLEX_STARTS.tries)
            .await
    }

    /// Counts a check of a waiting Plex sign-in (the waiting page asks
    /// every few seconds) against the address, up to `most` in 15 minutes.
    pub async fn count_plex_checks(
        &self,
        from: IpAddr,
        now: i64,
        most: u32,
    ) -> Result<Option<i64>, AuthError> {
        self.count_plex("plex-check", from, now, most).await
    }

    async fn count_plex(
        &self,
        kind: &'static str,
        from: IpAddr,
        now: i64,
        most: u32,
    ) -> Result<Option<i64>, AuthError> {
        self.run(move |db, _| {
            limits::forget_old(db, now)?;
            let subject = format!("{kind}-{}", address_subject(from));
            let limit = crate::auth::Limit {
                tries: most,
                within_seconds: PLEX_STARTS.within_seconds,
            };
            if let Some(wait) = limits::wait_needed(db, &subject, limit, now)? {
                return Ok(Some(wait));
            }
            limits::record_failure(db, &subject, now)?;
            Ok(None)
        })
        .await
    }

    /// Finishes a "Sign in with Plex" for this browser (f52): whether its
    /// PIN was approved, whether that person can use the chosen server, and
    /// then an ordinary sign-in. Run again (the waiting page does) until it
    /// is no longer [`PlexLogin::Waiting`].
    pub async fn finish_plex_login(
        &self,
        plex: &Plex,
        browser_token: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<PlexLogin, AuthError> {
        let Ok(Some(chosen)) = plex.chosen_server().await else {
            return Ok(PlexLogin::NotConnected);
        };
        let waiting = match plex.waiting(browser_token, Purpose::SignIn, now).await {
            Ok(Some(waiting)) => waiting,
            // Out of time, or not this browser's: nothing to keep.
            Ok(None) => return Ok(PlexLogin::NothingWaiting),
            Err(error) => return Err(plex_db(&error)),
        };
        let token = match plex.approved_token(&waiting).await {
            Ok(Some(token)) => token,
            Ok(None) => {
                return Ok(PlexLogin::Waiting { code: waiting.code });
            }
            Err(PlexError::Db(_)) => return Err(AuthError::Interrupted),
            Err(error) => {
                plex::log_failure(&error);
                return Ok(PlexLogin::Unreachable);
            }
        };
        // The PIN is used up whatever comes next, so it can't be replayed; a
        // request that finds it already used up stops here (#134).
        match plex.drop_pin(browser_token).await {
            Ok(true) => {}
            Ok(false) => return Ok(PlexLogin::NothingWaiting),
            Err(error) => return Err(plex_db(&error)),
        }
        let user = match plex.who(&token).await {
            Ok(user) => user,
            Err(PlexError::Db(_)) => return Err(AuthError::Interrupted),
            Err(error) => {
                plex::log_failure(&error);
                return Ok(PlexLogin::Unreachable);
            }
        };
        // Checked at every sign-in, not only at import: someone no longer
        // shared with can't sign in even with an account here.
        match plex.can_use_server(&token, &chosen.id).await {
            Ok(true) => {}
            Ok(false) => return Ok(PlexLogin::NotShared),
            Err(error) => {
                plex::log_failure(&error);
                return Ok(PlexLogin::Unreachable);
            }
        }
        let person = Person {
            id: user.id.to_string(),
            name: user.username,
            disabled: false,
        };
        self.run(move |db, _| {
            Ok(
                match sign_in_person(db, Service::Plex, &person, from, now)? {
                    Linked::Login(outcome) => PlexLogin::Login(outcome),
                    Linked::NameTaken => PlexLogin::NameTaken,
                    Linked::BadName => PlexLogin::BadName,
                },
            )
        })
        .await
    }
}

fn plex_db(error: &PlexError) -> AuthError {
    plex::log_failure(error);
    AuthError::Interrupted
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use super::*;
    use crate::auth::Session;

    fn db(online: bool) -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        if online {
            db.execute_batch(
                "INSERT OR REPLACE INTO settings (key, value)
                 VALUES ('exposure', 'online'), ('caddy_domain', 'example.test');",
            )
            .unwrap();
        }
        db
    }

    /// An admin (id 1) with a code app and/or a passkey.
    fn admin(db: &Connection, code_app: bool, passkey: bool) {
        db.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at)
             VALUES (1, 'Sam', 'sam', '!from-plex', 'admin', 1)",
        )
        .unwrap();
        if code_app {
            db.execute_batch(
                "INSERT INTO second_steps
                     (account_id, secret_sealed, confirmed_at, last_used_step, created_at)
                 VALUES (1, x'00', 1, 0, 1)",
            )
            .unwrap();
        }
        if passkey {
            db.execute_batch(
                "INSERT INTO passkeys
                     (account_id, name, credential_id, credential, domain, user_handle, added_at)
                 VALUES (1, 'key', 'c1', '{}', 'example.test',
                         '123e4567-e89b-12d3-a456-426614174000', 1)",
            )
            .unwrap();
        }
    }

    fn sign_in(db: &Connection) -> LoginOutcome {
        let from: IpAddr = "192.168.1.20".parse().unwrap();
        sign_in_account(db, AccountId::new(1), from, 1_000).unwrap()
    }

    /// Plex, Jellyfin and other logins (OIDC) all end in `sign_in_account`
    /// (#498, hardening row 3): an admin a service vouches for is asked for
    /// the second step, never given a two-step session without it.
    #[test]
    fn an_admin_a_service_vouches_for_is_asked_for_the_second_step() {
        // With a code app, at home or online: the code step.
        for online in [false, true] {
            let db = db(online);
            admin(&db, true, false);
            assert!(
                matches!(sign_in(&db), LoginOutcome::CodeNeeded { .. }),
                "online {online}"
            );
        }
        // Online without any second step: must set one up first.
        let online = db(true);
        admin(&online, false, false);
        assert!(matches!(sign_in(&online), LoginOutcome::SetUpNeeded { .. }));
        // Online with only a passkey: the passkey.
        let online = db(true);
        admin(&online, false, true);
        assert_eq!(sign_in(&online), LoginOutcome::PasskeyNeeded);
        // At home without any: an ordinary admin session, never a two-step one.
        let home = db(false);
        admin(&home, false, false);
        let LoginOutcome::LoggedIn(done) = sign_in(&home) else {
            panic!("expected a sign-in");
        };
        assert!(!matches!(done.session, Session::TwoStepAdmin(_)));
    }

    /// The three kinds really do share that one door.
    #[test]
    fn plex_jellyfin_and_other_logins_share_the_one_second_step_door() {
        let external = include_str!("external.rs");
        let links = include_str!("links.rs");
        // Plex and Jellyfin: `link_or_sign_in` ends in it. Other logins: links.rs.
        assert!(external.contains("Linked::Login(sign_in_account(db, id, from, now)?)"));
        assert!(links.contains("ProviderLogin::Login(sign_in_account(db, id, from, now)?)"));
    }
}
