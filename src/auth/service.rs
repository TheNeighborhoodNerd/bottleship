//! Accounts, logging in, sessions and two-factor, backed by the database
//! (f40, f43, f44, f46).
//!
//! This is the only code that turns something a person typed into one of the
//! proofs in [`super`]: it reads the stored password hash or two-factor
//! secret from the database itself, so a caller can't hand it a made-up one.
//!
//! Nothing here draws a screen or sets a cookie. Every function takes plain
//! values and answers with a plain outcome, so the same code serves whichever
//! way Bottleship's screens end up being built.

use std::fmt;
use std::net::IpAddr;
use std::sync::{Arc, OnceLock};

use rusqlite::{Connection, OptionalExtension};

use super::access_ends;
use super::activity::{self, Event, Record};
use super::directory::{GroupId, Rank, put_in_groups};
use super::email::email_of;
use super::limits::{self, account_subject, address_subject};
use super::password::{self, HashError, PasswordRefused};
use super::secrets::{self, CannotOpen, RandomUnavailable, SecretKey};
use super::totp::{self, TotpSecret};
use super::{
    Account, AccountId, AdminSession, AfterPassword, AwaitingSecondStep, CodeAccepted, Exposure,
    LoginComplete, PasswordChecked, RemovalRefused, Role, SecondStep, SecondStepSetUpRequired,
    Session, TwoStepAdminSession, UserSession, may_go_online, may_remove_second_step,
};
use crate::db::{Db, DbError};

/// A login waiting for its second step is forgotten after this long.
pub const PENDING_LOGIN_SECONDS: i64 = 10 * 60;
/// A session unused for this long ends.
pub const SESSION_IDLE_SECONDS: i64 = 14 * 24 * 60 * 60;
/// A session ends this long after logging in, however much it is used.
pub const SESSION_MAX_SECONDS: i64 = 60 * 24 * 60 * 60;
/// `last_seen_at` is only rewritten this often, to spare the disk.
const LAST_SEEN_STEP_SECONDS: i64 = 60;

pub const MAX_USERNAME_CHARS: usize = 64;

const EXPOSURE_SETTING: &str = "exposure";

/// Something went wrong inside Bottleship (not "wrong password"). The request
/// should fail with a general error; the detail is for the server's log.
#[derive(Debug)]
pub enum AuthError {
    Db(DbError),
    Sql(rusqlite::Error),
    Random,
    Hashing,
    /// A stored two-factor secret couldn't be opened with the key file.
    SealedSecretUnreadable,
    Interrupted,
    /// Reading or writing a website's files in the data folder failed.
    Files(std::io::Error),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Db(error) => write!(f, "{error}"),
            Self::Sql(error) => write!(f, "database error: {error}"),
            Self::Random => write!(f, "the system's random number source is not working"),
            Self::Hashing => write!(f, "a password could not be hashed"),
            Self::SealedSecretUnreadable => write!(
                f,
                "a stored two-factor secret can't be read; the key file may have been replaced"
            ),
            Self::Interrupted => write!(f, "a login task stopped unexpectedly"),
            Self::Files(error) => write!(
                f,
                "a subdomain's file could not be read or written: {error}"
            ),
        }
    }
}

impl std::error::Error for AuthError {}

impl From<rusqlite::Error> for AuthError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

impl From<RandomUnavailable> for AuthError {
    fn from(_: RandomUnavailable) -> Self {
        Self::Random
    }
}

impl From<CannotOpen> for AuthError {
    fn from(_: CannotOpen) -> Self {
        Self::SealedSecretUnreadable
    }
}

impl From<HashError> for AuthError {
    fn from(error: HashError) -> Self {
        match error {
            HashError::Random => Self::Random,
            HashError::Hashing => Self::Hashing,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsernameRefused {
    Empty,
    TooLong,
    /// Invisible characters, other space characters, or spaces in the wrong
    /// places (at the ends, or two in a row).
    BadCharacters,
    /// The name's only problem is ordinary spaces, and they work only when
    /// Bottleship is connected to Jellyfin.
    SpacesNotAllowed,
}

/// Whether a new username may have spaces (2026-12-13): only when
/// Bottleship is connected to Jellyfin, whose "your name is your name" rule
/// gives people names like "John Smith". Two values, not a bool, so each
/// caller says what it means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpacesAllowed {
    /// No spaces at all (setup, Plex, sign-in providers, no Jellyfin).
    No,
    /// One ordinary space at a time, only between other characters.
    SingleBetweenWords,
}

impl SpacesAllowed {
    /// The answer for names made by hand (the join page, Add user):
    /// spaces only while Jellyfin is connected.
    pub async fn for_new_names(jellyfin: &crate::jellyfin::Jellyfin) -> Self {
        match jellyfin.connection().await {
            Ok(Some(_)) => Self::SingleBetweenWords,
            _ => Self::No,
        }
    }
}

/// What [`Auth::reset_password_from_server_shell`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerReset {
    /// The new password, printed once by the command.
    Reset {
        temporary: String,
    },
    NoSuchAccount,
    /// Its password is another service's (Jellyfin, step 17; Plex, step
    /// 18): reset it there.
    External(super::Service),
}

/// What [`Auth::reset_password`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordResetOutcome {
    /// The new password, to show the admin once. It is stored only hashed.
    Done { temporary: String },
    /// The account was deleted meanwhile.
    Gone,
    /// An admin's own password is changed on the account page.
    IsYou,
    /// The account is ranked above the admin asking (2026-11-15: nobody
    /// affects a higher rank). The Admin's password is reset only on the
    /// server, with `bottleship reset-password`.
    Outranked,
    /// Its password is another service's (Jellyfin, step 17; Plex, step
    /// 18): reset it there.
    External(super::Service),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewAccountOutcome {
    Created(AccountId),
    /// An admin account already exists, so first-run set-up is over.
    AlreadySetUp,
    UsernameTaken,
    UsernameRefused(UsernameRefused),
    PasswordRefused(PasswordRefused),
    /// Only THE Admin makes a Co-Admin (2026-11-22, #178).
    CoAdminByAdminOnly,
}

/// A finished login: the token for the browser's cookie, and what it grants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedIn {
    pub token: String,
    pub session: Session,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginOutcome {
    LoggedIn(LoggedIn),
    /// Right password; now ask for the code. `pending` identifies this
    /// half-finished login and is good for nothing else.
    CodeNeeded {
        pending: String,
    },
    /// Right password, but this admin must set up two-factor before going on
    /// (Bottleship is online).
    SetUpNeeded {
        pending: String,
    },
    /// Right password, but this account finishes signing in only with its
    /// passkey (an online admin whose second step is a passkey).
    PasskeyNeeded,
    /// Deliberately the same answer for "no such user" and "wrong password".
    WrongUsernameOrPassword,
    TooManyTries {
        wait_seconds: i64,
    },
    /// The account (or the name typed) has had too many wrong passwords from
    /// outside (#498). Said the same for a name nobody has. A passkey or a
    /// sign-in from home still works, and the page says so.
    AccountBlocked {
        wait_seconds: i64,
    },
    /// They proved who they are (password, then code if they have one, a
    /// passkey, or a service that vouched for them), but their access has
    /// ended (#315). Never given to someone who hasn't proved it.
    AccessEnded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeOutcome {
    LoggedIn(LoggedIn),
    /// The code was right, but their access has ended (#315).
    AccessEnded,
    WrongCode,
    TooManyTries {
        wait_seconds: i64,
    },
    /// This was the account's third wrong code in a row (#498): the password
    /// is probably known to someone else. The visible answer is exactly the
    /// wrong-code answer (the wait that follows is silent, so it can't be
    /// used to tell a real pending sign-in from a made-up one); `tell` is the
    /// address to email about it, given once a run, on this try.
    WrongCodeLimitReached {
        tell: Option<String>,
    },
    /// The half-finished login is unknown or too old. Start again.
    Expired,
}

/// What to show someone setting up two-factor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetUpDetails {
    pub secret: TotpSecret,
    pub username: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetUpStart {
    Started(SetUpDetails),
    /// Two-factor is already set up. It must be removed before a new set-up.
    AlreadySetUp,
    /// The session or half-finished login is unknown or too old.
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetUpConfirm<T> {
    /// Two-factor is on. The recovery codes are shown now and never again.
    Done {
        result: T,
        recovery_codes: Vec<String>,
    },
    WrongCode,
    TooManyTries {
        wait_seconds: i64,
    },
    /// No set-up was started, or the session or login is unknown or too old.
    NothingToConfirm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveOutcome {
    Removed,
    Refused(RemovalRefused),
    WrongPassword,
    TooManyTries { wait_seconds: i64 },
    NotSetUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordChangeOutcome {
    /// Changed. Every other browser signed in to the account was signed out.
    Changed,
    WrongPassword,
    TooManyTries {
        wait_seconds: i64,
    },
    /// The new password breaks a rule.
    Refused(PasswordRefused),
    /// The new password is the one they already have. Said only after the
    /// current password was proved right, so it reveals nothing. Without it,
    /// someone told to choose their own password (after an admin or the
    /// server gave them one) could keep the given one by typing it again
    /// (2026-11-12 build review).
    SameAsCurrent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResetOutcome {
    /// Done. `tell` is the account's confirmed email address, if it has one:
    /// the command emails it so the owner learns it happened (#498).
    Reset {
        tell: Option<String>,
    },
    NoSuchAccount,
    NotSetUp,
}

/// One logged-in browser, as listed under "your devices".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: i64,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub passed_second_step: bool,
}

/// What a person sees about their own account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountSummary {
    /// The name as the person typed it when the account was made.
    pub username: String,
    pub role: Role,
    pub second_step: SecondStep,
    /// Signs in with Jellyfin or Plex: the password is theirs, changed
    /// there, not here.
    pub external: Option<super::Service>,
    /// The Admin Bottleship was set up with: the one account that can't be deleted.
    pub owner: bool,
    /// The rank people know them by (Admin, Co-Admin, Super User, ...),
    /// finer than `role`: a Co-Admin and the Admin share a role.
    pub rank: super::Rank,
    /// They may turn two-factor off now. An admin may not while Bottleship
    /// is online, so the page doesn't offer a form the server would refuse.
    pub may_remove_second_step: bool,
    /// How many separate ways they have through the second step: each
    /// passkey, the code app, and its recovery codes while some are unused.
    /// One is a single point of failure (#498, hardening row 1).
    pub second_step_ways: usize,
}

/// What [`Auth::create`] needs to make an account.
struct NewAccount<'a> {
    username: &'a str,
    password: &'a str,
    role: Role,
    /// The stored rank word for a signed-in (non-admin) rank.
    member_rank: &'static str,
    groups: Vec<GroupId>,
    /// The admin who made it; `None` for the first admin.
    made_by: Option<AccountId>,
    from: Option<IpAddr>,
    /// Whether the name may have spaces (see [`SpacesAllowed`]).
    spaces: SpacesAllowed,
}

/// The doorway to everything about accounts and logging in.
#[derive(Clone)]
pub struct Auth {
    db: Db,
    key: Arc<SecretKey>,
    /// Limits how many password hashes run at once. Each needs about 19 MiB,
    /// so without a limit a burst of requests could use all of a small
    /// machine's memory.
    hashing: Arc<tokio::sync::Semaphore>,
    /// Places for tries waiting on another service's answer, per address
    /// (see `external::AskingPlace`).
    pub(super) asking: super::external::Asking,
    pub(super) imports: super::importing::Imports,
    /// The site being shown or edited: the main site unless [`Auth::in_site`].
    pub(super) site: Option<crate::hub_site::HubSiteId>,
    /// `BOTTLESHIP_SECOND_STEP` (#412).
    second_step_rule: super::SecondStepRule,
}

/// How long a used or run-out email link, or a dismissed alert, is kept.
const KEEP_USED_SECONDS: i64 = 24 * 60 * 60;
/// How long an admin alert is kept at most.
const KEEP_ALERT_SECONDS: i64 = 7 * 24 * 60 * 60;
/// How often the old rows are cleared away.
const TIDY_EVERY: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Deletes what can never matter again: sessions and half-finished logins
/// that ran out, email links used or run out over a day ago, alerts
/// dismissed or a week old, and guessing records past the longest window.
/// Run when someone signs in and every hour ([`keep_tidy`]).
pub fn forget_old_rows(db: &Connection, now: i64) -> rusqlite::Result<()> {
    limits::forget_old(db, now)?;
    db.prepare("DELETE FROM pending_logins WHERE expires_at <= ?1")?
        .execute([now])?;
    db.prepare("DELETE FROM second_steps WHERE confirmed_at IS NULL AND created_at <= ?1")?
        .execute([now - PENDING_LOGIN_SECONDS])?;
    db.prepare("DELETE FROM sessions WHERE expires_at <= ?1 OR last_seen_at <= ?2")?
        .execute((now, now - SESSION_IDLE_SECONDS))?;
    db.prepare(
        "DELETE FROM email_links
         WHERE (used_at IS NOT NULL AND used_at <= ?1) OR expires_at <= ?1",
    )?
    .execute([now - KEEP_USED_SECONDS])?;
    db.prepare("DELETE FROM admin_alerts WHERE dismissed_at IS NOT NULL OR raised_at <= ?1")?
        .execute([now - KEEP_ALERT_SECONDS])?;
    Ok(())
}

/// Runs for as long as Bottleship does: clears the old rows every hour.
pub async fn keep_tidy(auth: Auth) {
    loop {
        tokio::time::sleep(TIDY_EVERY).await;
        let now = crate::web::now();
        if let Err(error) = auth.run(move |db, _| Ok(forget_old_rows(db, now)?)).await {
            crate::web::log_problem(&error);
        }
    }
}

/// How many password hashes may run at the same time.
const SIMULTANEOUS_HASHES: usize = 3;

/// A share in the same limit as password hashing, for other slow,
/// memory-hungry work (a backup passphrase's stretching counts as one hash).
#[derive(Clone, Debug)]
pub struct HashingGate(Option<Arc<tokio::sync::Semaphore>>);

impl HashingGate {
    /// No limit (the `bottleship restore` command, tests of other things).
    pub fn unlimited() -> Self {
        Self(None)
    }

    /// Waits for a free place. Keep the result until the work is done.
    pub async fn hold(&self) -> Result<Option<tokio::sync::OwnedSemaphorePermit>, AuthError> {
        match &self.0 {
            None => Ok(None),
            Some(places) => Arc::clone(places)
                .acquire_owned()
                .await
                .map(Some)
                .map_err(|_| AuthError::Interrupted),
        }
    }

    /// Like [`HashingGate::hold`], for a helper thread (`spawn_blocking`).
    /// Outside a running server there is nothing to wait for.
    pub fn hold_on_helper_thread(&self) -> Option<tokio::sync::OwnedSemaphorePermit> {
        let places = Arc::clone(self.0.as_ref()?);
        let runtime = tokio::runtime::Handle::try_current().ok()?;
        runtime.block_on(places.acquire_owned()).ok()
    }
}

pub(super) struct AccountRow {
    pub(super) account: Account,
    pub(super) username: String,
    pub(super) password_hash: String,
}

impl Auth {
    pub fn new(db: Db, key: SecretKey) -> Self {
        Self {
            db,
            key: Arc::new(key),
            hashing: Arc::new(tokio::sync::Semaphore::new(SIMULTANEOUS_HASHES)),
            asking: super::external::Asking::default(),
            imports: super::importing::Imports::default(),
            site: None,
            second_step_rule: super::SecondStepRule::Required,
        }
    }

    /// With `BOTTLESHIP_SECOND_STEP` as the environment says (#412).
    #[must_use]
    pub fn with_second_step_rule(mut self, rule: super::SecondStepRule) -> Self {
        self.second_step_rule = rule;
        self
    }

    /// `BOTTLESHIP_SECOND_STEP` (#412).
    pub fn second_step_rule(&self) -> super::SecondStepRule {
        self.second_step_rule
    }

    /// At start-up: writes a change of `BOTTLESHIP_SECOND_STEP` since the
    /// last start to the activity log, so switching it on (or off) is never
    /// silent (#412). Nothing is written while it stays the same.
    pub async fn note_second_step_rule(&self, now: i64) -> Result<(), AuthError> {
        const SEEN: &str = "second_step_rule_seen";
        let rule = self.second_step_rule.name();
        self.run(move |db, _| {
            let before: String = db
                .query_row("SELECT value FROM settings WHERE key = ?1", [SEEN], |row| {
                    row.get(0)
                })
                .optional()?
                .unwrap_or_else(|| super::SecondStepRule::Required.name().to_string());
            if before != rule {
                db.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2)
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value,
                         updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
                    (SEEN, rule),
                )?;
                activity::record_system_change(
                    db,
                    now,
                    Event::SettingChanged,
                    "BOTTLESHIP_SECOND_STEP",
                    (before.as_str(), rule),
                    None,
                )?;
            }
            Ok(())
        })
        .await
    }

    /// The hashing limit, shared with backups' passphrase stretching.
    pub fn hashing_gate(&self) -> HashingGate {
        HashingGate(Some(Arc::clone(&self.hashing)))
    }

    /// What the gate signs `X-Bottleship-User` with (step 28). `None` only if
    /// the key can't be worked out (never, in practice).
    pub fn identity_signer(&self) -> Option<super::identity::IdentitySigner> {
        super::identity::IdentitySigner::new(&self.key)
    }

    /// What app widgets use to seal and open their keys. It can only do
    /// that (see [`WidgetSealer`]).
    pub fn widget_sealer(&self) -> super::WidgetSealer {
        super::secrets::WidgetSealer::new(Arc::clone(&self.key))
    }

    /// What backups use to keep their passphrase's key (see
    /// [`super::BackupSealer`]).
    pub fn backup_sealer(&self) -> super::BackupSealer {
        super::secrets::BackupSealer::new(Arc::clone(&self.key))
    }

    pub fn map_share_sealer(&self) -> super::MapShareSealer {
        super::secrets::MapShareSealer::new(Arc::clone(&self.key))
    }

    pub fn pihole_sealer(&self) -> super::PiholeSealer {
        super::secrets::PiholeSealer::new(Arc::clone(&self.key))
    }

    pub fn traefik_sealer(&self) -> super::TraefikSealer {
        super::secrets::TraefikSealer::new(Arc::clone(&self.key))
    }

    /// Signs contact forms' tickets (step 33).
    pub fn contact_tickets(&self) -> Option<crate::contact::Tickets> {
        self.key
            .derived(b"contact form tickets")
            .map(crate::contact::Tickets::new)
    }

    /// Bottleship's key pair for Ghostship's channel (step 44a), worked out
    /// from its own key: a restored backup keeps its machines paired, a new
    /// install has a new key (so its machines must pair again).
    pub fn ghostship_keys(&self) -> Option<ghostship_proto::Keypair> {
        self.key
            .derived(b"ghostship static key v1")
            .map(ghostship_proto::Keypair::from_private)
    }

    /// Seals Git sources' webhook secrets and read tokens (step 34).
    pub fn git_sealer(&self) -> super::GitSealer {
        super::secrets::GitSealer::new(Arc::clone(&self.key))
    }

    pub fn cloudflare_sealer(&self) -> super::CloudflareSealer {
        super::secrets::CloudflareSealer::new(Arc::clone(&self.key))
    }

    pub fn mail_sealer(&self) -> super::MailSealer {
        super::secrets::MailSealer::new(Arc::clone(&self.key))
    }

    pub fn jellyfin_sealer(&self) -> super::JellyfinSealer {
        super::secrets::JellyfinSealer::new(Arc::clone(&self.key))
    }

    pub fn check_sealer(&self) -> super::CheckSealer {
        super::secrets::CheckSealer::new(Arc::clone(&self.key))
    }

    pub fn plex_sealer(&self) -> super::PlexSealer {
        super::secrets::PlexSealer::new(Arc::clone(&self.key))
    }

    pub fn provider_sealer(&self) -> super::ProviderSealer {
        super::secrets::ProviderSealer::new(Arc::clone(&self.key))
    }

    /// Runs slow password work on a helper thread, waiting for a free place
    /// first (see [`Auth::hashing`]).
    pub(super) async fn hash_work<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let place = self.hashing_place().await?;
        let (done, _place) = Self::hash_in_place(place, work).await?;
        Ok(done)
    }

    /// Waits for one of the [`SIMULTANEOUS_HASHES`] places. Keep it until the
    /// slow work is done, then pass it to [`Auth::hash_in_place`].
    async fn hashing_place(&self) -> Result<tokio::sync::OwnedSemaphorePermit, AuthError> {
        Arc::clone(&self.hashing)
            .acquire_owned()
            .await
            .map_err(|_| AuthError::Interrupted)
    }

    /// Runs slow password work on a helper thread with a place already held,
    /// and hands the place back, for a caller that must keep it a little
    /// longer (sign-in keeps it until the try is settled). The helper thread
    /// owns the place while it works, so a request dropped half-way (the
    /// browser gave up) can't free the place while the hash still runs.
    /// Never take a second place while holding one: with every place held
    /// that way, all of them would wait for each other forever.
    async fn hash_in_place<T, F>(
        place: tokio::sync::OwnedSemaphorePermit,
        work: F,
    ) -> Result<(T, tokio::sync::OwnedSemaphorePermit), AuthError>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        tokio::task::spawn_blocking(move || (work(), place))
            .await
            .map_err(|_| AuthError::Interrupted)
    }

    /// Runs `work` in one database transaction: all of it is saved, or (on an
    /// error) none of it.
    /// The same doorway, set to one site of the hub, for the settings that
    /// belong to a site (name, look, logo, homepage choices). Everything
    /// else it does is the same.
    pub fn in_site(&self, site: crate::hub_site::HubSiteId) -> Self {
        Self {
            site: Some(site),
            ..self.clone()
        }
    }

    /// The site this doorway reads and writes: the one [`Auth::in_site`]
    /// set, else the site of the request being answered (the main site
    /// outside a request).
    pub(super) fn site(&self) -> crate::hub_site::HubSiteId {
        self.site.unwrap_or_else(crate::web::ui::Ui::chosen_site)
    }

    pub(super) async fn run<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection, &SecretKey) -> Result<T, AuthError> + Send + 'static,
    {
        let key = Arc::clone(&self.key);
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let result = work(&transaction, &key);
                if result.is_ok() {
                    transaction.commit()?;
                }
                Ok(result)
            })
            .await
            .map_err(AuthError::Db)?
    }

    /// Like [`Auth::run`], on a read-only connection that runs alongside
    /// other reads and writes (issue #12). For work that changes nothing.
    pub(super) async fn read<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection, &SecretKey) -> Result<T, AuthError> + Send + 'static,
    {
        let key = Arc::clone(&self.key);
        self.db
            .read(move |connection| Ok(work(connection, &key)))
            .await
            .map_err(AuthError::Db)?
    }

    // ----- accounts -------------------------------------------------------

    /// True on a fresh install: no admin exists yet, so the first visitor is
    /// asked to create one (f02). There is no default account or password.
    pub async fn needs_first_admin(&self) -> Result<bool, AuthError> {
        self.read(|db, _| Ok(!admin_exists(db)?)).await
    }

    /// Creates the first admin account. Works exactly once per install.
    pub async fn create_first_admin(
        &self,
        username: &str,
        password: &str,
        now: i64,
    ) -> Result<NewAccountOutcome, AuthError> {
        self.create(
            NewAccount {
                username,
                password,
                role: Role::Admin,
                member_rank: "user",
                groups: Vec::new(),
                made_by: None,
                from: None,
                spaces: SpacesAllowed::No,
            },
            now,
            true,
        )
        .await
    }

    /// Creates another account, in no groups. Only an admin can ask.
    pub async fn create_account(
        &self,
        who: &AdminSession,
        username: &str,
        password: &str,
        role: Role,
        now: i64,
    ) -> Result<NewAccountOutcome, AuthError> {
        let rank = match role {
            Role::Admin => Rank::CoAdmin,
            Role::Member => Rank::User,
        };
        self.create_account_in_groups(
            who,
            username,
            password,
            rank,
            Vec::new(),
            None,
            SpacesAllowed::No,
            now,
        )
        .await
    }

    /// Creates another account and puts it in `groups`, all at once. Only an
    /// admin can ask. `from` is the admin's address, for the activity log.
    #[expect(
        clippy::too_many_arguments,
        reason = "each is a separate thing the admin chose; a struct would only rename them"
    )]
    pub async fn create_account_in_groups(
        &self,
        who: &AdminSession,
        username: &str,
        password: &str,
        rank: Rank,
        groups: Vec<GroupId>,
        from: Option<IpAddr>,
        spaces: SpacesAllowed,
        now: i64,
    ) -> Result<NewAccountOutcome, AuthError> {
        // Nobody is made the Admin: there is one, who installed Bottleship.
        let rank = if rank == Rank::Admin {
            Rank::CoAdmin
        } else {
            rank
        };
        // Only THE Admin makes a Co-Admin: one Co-Admin can't make another
        // that no other Co-Admin could then undo (2026-11-22, #178).
        if rank == Rank::CoAdmin {
            let actor = who.account_id();
            let owner = self
                .read(move |db, _| Ok(super::co_admin::is_owner(db, actor)?))
                .await?;
            if !owner {
                return Ok(NewAccountOutcome::CoAdminByAdminOnly);
            }
        }
        self.create(
            NewAccount {
                username,
                password,
                role: rank.role(),
                member_rank: rank.member_key(),
                groups,
                made_by: Some(who.account_id()),
                from,
                spaces,
            },
            now,
            false,
        )
        .await
    }

    async fn create(
        &self,
        new: NewAccount<'_>,
        now: i64,
        first_admin_only: bool,
    ) -> Result<NewAccountOutcome, AuthError> {
        let NewAccount {
            username,
            password,
            role,
            member_rank,
            groups,
            made_by,
            from,
            spaces,
        } = new;
        let username = username.trim().to_string();
        if let Err(refused) = check_username(&username, spaces) {
            return Ok(NewAccountOutcome::UsernameRefused(refused));
        }
        if let Err(refused) = password::check_new_password(&username, password) {
            return Ok(NewAccountOutcome::PasswordRefused(refused));
        }
        // Cheap check first, so set-up being over doesn't cost a slow hash.
        if first_admin_only && !self.needs_first_admin().await? {
            return Ok(NewAccountOutcome::AlreadySetUp);
        }

        let password = password.to_string();
        let hash = self
            .hash_work(move || password::hash_password(&password))
            .await??;

        self.run(move |db, _| {
            // Checked again inside the transaction: two people racing to
            // claim a fresh install can't both win.
            if first_admin_only && admin_exists(db)? {
                return Ok(NewAccountOutcome::AlreadySetUp);
            }
            if name_taken(db, &username)? {
                return Ok(NewAccountOutcome::UsernameTaken);
            }
            let id = insert_account(db, &username, &hash, role, member_rank, now)?;
            put_in_groups(db, id, &groups)?;
            if first_admin_only {
                // The setup code (#497) is used up with the Admin it let in.
                super::setup_code::use_up(db)?;
            }
            if made_by.is_some() {
                // 2026-11-12: someone whose account an admin made must
                // choose their own password the first time they sign in.
                db.prepare("UPDATE accounts SET must_change_password = 1 WHERE id = ?1")?
                    .execute([id.get()])?;
            } else if first_admin_only {
                // The person who installed Bottleship: THE admin, whom other admins
                // can't remove or demote.
                db.prepare("UPDATE accounts SET owner = 1 WHERE id = ?1")?
                    .execute([id.get()])?;
            }
            // The first admin made their own account.
            let actor = made_by.unwrap_or(id);
            activity::record(
                db,
                now,
                Record::new(Event::AccountCreated, Some(actor), from).subject(&username),
            )?;
            Ok(NewAccountOutcome::Created(id))
        })
        .await
    }

    // ----- logging in -----------------------------------------------------

    /// The password step, from an address that is not known to be at home.
    /// `from` is the address the request came from. The web pages use
    /// [`Auth::start_login_at`], which says whether the visitor is at home.
    pub async fn start_login(
        &self,
        username: &str,
        password: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<LoginOutcome, AuthError> {
        self.start_login_at(username, password, from, false, now)
            .await
    }

    /// The password step. `from` is the address the request came from and
    /// `at_home` whether the visitor's home sign-in may skip the account's
    /// limit (a higher cap applies): the caller's answer from [`limits::home_gets_higher_account_limit`]
    /// (at home by the gate's own test, and addresses not masked).
    ///
    /// The per-account wrong-password limit (#498) is higher from home
    /// ([`limits::HOME_PER_ACCOUNT`], [`limits::home_gets_higher_account_limit`]), and an account with
    /// two-factor is never stopped by it: over the limit, sign-in goes on to
    /// the code step whether or not the password was right, so the block
    /// never says which it was (it does show that the name is a real
    /// two-factor account, which an unknown name never gets). The
    /// per-address limit always applies.
    pub async fn start_login_at(
        &self,
        username: &str,
        password: &str,
        from: IpAddr,
        at_home: bool,
        now: i64,
    ) -> Result<LoginOutcome, AuthError> {
        enum Before {
            /// The visitor's address is blocked. Answered at once: that says
            /// nothing about any account.
            AddressWait(i64),
            /// This name is blocked, whether or not an account has it.
            NameWait(i64),
            /// No account has this name. The try is already counted.
            Unknown,
            /// The try is already counted against the account and the
            /// address (these rows), and is taken back if the password is
            /// right (but not over the limit: see the last flag).
            /// The last flag: the account is over its wrong-password limit,
            /// has two-factor, and so goes on to the code step anyway.
            Found(AccountRow, [i64; 2], bool),
        }

        let key = username_key(username.trim());
        // Guesses at names with no account are counted under the name too,
        // and block it after the same number of tries as a real account
        // without two-factor, so "blocked" alone doesn't show that a name is
        // real. A real account *with* two-factor is the known exception
        // (#498): over the limit it goes on to the code step instead of
        // being blocked, so someone who has made 50 or more tries an hour at
        // a name can tell it is a real two-factor account. Accepted and
        // written down in docs/HARDENING.md (remaining lockouts).
        let name = name_subject(&key);
        // The caller already asked `limits::home_gets_higher_account_limit`
        // (the web page knows whether addresses look masked). From home the
        // cap is higher, for real and unknown names alike, so home can't be
        // used to tell them apart.
        let account_limit = if at_home {
            limits::HOME_PER_ACCOUNT
        } else {
            limits::limits().per_account
        };

        // A blocked address is turned away before it queues for a hashing
        // place, so a flood from one can't hold up everyone else's sign-ins.
        // (Checked again below, in the same step as the count.)
        if let Some(wait_seconds) = self
            .read(move |db, _| Ok(address_wait(db, from, now)?))
            .await?
        {
            return Ok(LoginOutcome::TooManyTries { wait_seconds });
        }
        // The try is counted only once it has a hashing place (issue #35).
        // Counted while still waiting in the queue, right passwords from one
        // shared address (a household, a mobile network) piled up as "wrong
        // tries" and tripped the limit. With the place held first, at most
        // SIMULTANEOUS_HASHES tries are ever counted and not yet settled,
        // fewer than the limit, and the count still happens in the same step
        // as the check, before the slow work, so a burst can't slip past it.
        let place = self.hashing_place().await?;
        let before = self
            .run(move |db, _| {
                forget_old_rows(db, now)?;
                if let Some(wait) = address_wait(db, from, now)? {
                    return Ok(Before::AddressWait(wait));
                }
                // Each try is counted here, in the same step as the check
                // above, before the slow password work starts. Counted only
                // after that work, a burst of tries sent at once would all
                // pass the check first.
                let Some(row) = account_by_key(db, &key)? else {
                    if let Some(wait) = limits::wait_needed(db, &name, account_limit, now)? {
                        return Ok(Before::NameWait(wait));
                    }
                    limits::record_failure(db, &name, now)?;
                    limits::record_failure(db, &address_subject(from), now)?;
                    return Ok(Before::Unknown);
                };
                let over = limits::wait_needed(
                    db,
                    &account_subject(row.account.id.get()),
                    account_limit,
                    now,
                )?;
                let over_limit = over.is_some();
                let carries_on = over_limit && row.account.second_step == SecondStep::SetUp;
                if let (Some(wait), true) = (over, over_limit && !carries_on) {
                    return Ok(Before::NameWait(wait));
                }
                let charged = charge_failures(db, row.account.id, from, now)?;
                Ok(Before::Found(row, charged, carries_on))
            })
            .await?;

        let (row, charged, carries_on) = match before {
            Before::AddressWait(wait_seconds) => {
                drop(place);
                return Ok(LoginOutcome::TooManyTries { wait_seconds });
            }
            Before::NameWait(wait_seconds) => {
                // Spend the time a real check takes, so a blocked real
                // account doesn't answer faster than a blocked unknown name.
                Self::spend_decoy_time_in(place, password).await?;
                return Ok(LoginOutcome::AccountBlocked { wait_seconds });
            }
            Before::Unknown => {
                // Do the same slow work as for a real account, so the time
                // taken doesn't reveal which usernames exist.
                Self::spend_decoy_time_in(place, password).await?;
                self.run(move |db, _| {
                    // The try was counted before the slow work.
                    // The typed name is not kept: it is often a password
                    // typed into the wrong box.
                    activity::record(
                        db,
                        now,
                        Record::new(Event::SignInFailedUnknownName, None, Some(from)),
                    )?;
                    Ok(())
                })
                .await?;
                return Ok(LoginOutcome::WrongUsernameOrPassword);
            }
            Before::Found(row, charged, carries_on) => (row, charged, carries_on),
        };

        let stored = row.password_hash.clone();
        // A Jellyfin account has no Bottleship password: check against the decoy,
        // so it takes as long as a real one and doesn't reveal which names
        // are Jellyfin accounts (a review of step 17). It never matches.
        let from_service = super::external::is_no_password(&row.password_hash);
        let checked = if from_service {
            decoy_hash().unwrap_or_default().to_string()
        } else {
            row.password_hash.clone()
        };
        let typed = password.to_string();
        // Always done, then combined: `!from_service && …` would skip the
        // slow work for Jellyfin names and undo the point of the decoy.
        // The place comes back and is kept until the try is settled below
        // (refunded or left counted), so a freed place can't let a new try be
        // counted while this one still is.
        let (hashed, _place) =
            Self::hash_in_place(place, move || password::password_matches(&checked, &typed))
                .await?;
        let matches = hashed && !from_service;

        let account = row.account;
        self.run(move |db, _| {
            // A wrong password: normally the one answer. Over the limit, for
            // an account with two-factor, a made-up half-finished sign-in
            // that looks like the real one and fails at the end (#498).
            let refused = |db: &Connection| -> Result<LoginOutcome, AuthError> {
                if carries_on {
                    return Ok(LoginOutcome::CodeNeeded {
                        pending: store_pending(db, account.id, "code_decoy", now)?,
                    });
                }
                Ok(LoginOutcome::WrongUsernameOrPassword)
            };
            if !matches {
                // Already counted, before the password was checked.
                activity::record(
                    db,
                    now,
                    Record::new(Event::SignInFailed, Some(account.id), Some(from)),
                )?;
                return refused(db);
            }
            // The password was right: take back the try counted for it. Not
            // over the limit, though: there a right and a wrong password must
            // leave the same trace, or the address's own limit would say
            // which it was.
            if !carries_on {
                refund_failures(db, charged)?;
            }
            // The account may have changed while the password was being
            // checked (two-factor just set up, say), so read it again. If
            // the password itself changed (an admin gave a new one), the one
            // typed no longer counts.
            let Some(now_stored) = account_row_by_id(db, account.id)? else {
                return refused(db);
            };
            if now_stored.password_hash != stored {
                return refused(db);
            }
            let account = now_stored.account;
            let checked = PasswordChecked::for_account(account);
            let after = checked.next(read_exposure(db)?);
            // Over the limit, only the code step may follow (the account
            // lost its two-factor while the password was being checked).
            if carries_on && !matches!(after, AfterPassword::CodeNeeded(_)) {
                return refused(db);
            }
            match after {
                AfterPassword::Complete(done) => {
                    limits::clear(db, &account_subject(account.id.get()))?;
                    // The proof is made here, from a fresh read, in the
                    // transaction that stores the session (#315).
                    let Some(open) = access_ends::check(db, account.id, now)? else {
                        access_ends::log_refused(db, account.id, from, now)?;
                        return Ok(LoginOutcome::AccessEnded);
                    };
                    Ok(LoginOutcome::LoggedIn(store_session(
                        db, done, open, from, now,
                    )?))
                }
                AfterPassword::CodeNeeded(waiting) => Ok(LoginOutcome::CodeNeeded {
                    pending: store_pending(db, waiting.account_id(), "code", now)?,
                }),
                AfterPassword::SetUpNeeded(setting_up) => Ok(LoginOutcome::SetUpNeeded {
                    pending: store_pending(db, setting_up.account_id(), "set_up", now)?,
                }),
                AfterPassword::PasskeyNeeded => {
                    // The right password for an admin whose second step is a
                    // passkey: worth seeing in the log if it wasn't them.
                    activity::record(
                        db,
                        now,
                        Record::new(Event::PasskeyNeeded, Some(account.id), Some(from)),
                    )?;
                    Ok(LoginOutcome::PasskeyNeeded)
                }
            }
        })
        .await
    }

    /// Checks the typed password against a throwaway hash in an already held
    /// hashing place, discarding the result, so that answers about unknown or
    /// blocked names take as long as answers about real ones.
    async fn spend_decoy_time_in(
        place: tokio::sync::OwnedSemaphorePermit,
        password: &str,
    ) -> Result<(), AuthError> {
        let typed = password.to_string();
        let ((), _place) = Self::hash_in_place(place, move || {
            if let Some(hash) = decoy_hash() {
                password::password_matches(hash, &typed);
            }
        })
        .await?;
        Ok(())
    }

    /// The second step: a six-digit app code, or an unused recovery code.
    ///
    /// Wrong codes (recovery codes too) have their own count per account,
    /// apart from wrong passwords, with a doubling wait after the first two
    /// ([`limits::code_wait_after`], #498). The wait is silent, and the
    /// third wrong code tells the owner: see
    /// [`CodeOutcome::WrongCodeLimitReached`].
    /// A half-finished sign-in that was made up for a wrong password (over
    /// the password limit) answers exactly like a real one, never accepts
    /// anything, and counts only against the address.
    pub async fn finish_login_with_code(
        &self,
        pending: &str,
        typed: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<CodeOutcome, AuthError> {
        let pending_hash = secrets::fingerprint(pending);
        let typed = typed.to_string();
        self.run(move |db, key| {
            let Some((account, made_up)) = pending_code_account(db, &pending_hash, now)? else {
                return Ok(CodeOutcome::Expired);
            };
            if let Some(wait_seconds) = address_wait(db, from, now)? {
                return Ok(CodeOutcome::TooManyTries { wait_seconds });
            }
            let code_subject = limits::code_subject(account.id.get());
            // Silent wait (#498): while the account waits
            // between codes, every code (a right one too) is answered exactly
            // like a wrong one, and nothing new is counted for the account. A
            // made-up sign-in answers the same, so the answer never depends
            // on the account's count. Only the address is charged, as for any
            // wrong code.
            let paused = limits::code_wait(db, &code_subject, now)?.is_some();
            if made_up || paused {
                // The same reads a real wrong code makes (its set-up, its
                // count), so the answer takes about as long either way.
                let _same_work: i64 = db.query_row(
                    "SELECT COUNT(*) FROM second_steps WHERE account_id = ?1",
                    [account.id.get()],
                    |row| row.get(0),
                )?;
                let _same_count = limits::code_misses(db, &code_subject, now)?;
                limits::record_aimed_failure(
                    db,
                    &limits::address_subject(from),
                    Some(account.id.get()),
                    now,
                )?;
                return Ok(CodeOutcome::WrongCode);
            }
            let Some(proof) = check_code(db, key, account.id, &typed, now, true)? else {
                limits::record_aimed_failure(
                    db,
                    &limits::address_subject(from),
                    Some(account.id.get()),
                    now,
                )?;
                limits::record_aimed_failure(db, &code_subject, Some(account.id.get()), now)?;
                activity::record(
                    db,
                    now,
                    Record::new(Event::WrongCode, Some(account.id), Some(from)),
                )?;
                // The third wrong code in a row: the password is probably
                // known to someone else. Said in the log, and to the
                // account's confirmed address if it has one (the caller
                // emails it), once a run: the count only grows until a right
                // code or a quiet day clears it.
                if limits::code_misses(db, &code_subject, now)? == limits::CODES_BEFORE_EMAIL {
                    activity::record(
                        db,
                        now,
                        Record::new(Event::CodeLimitReached, Some(account.id), Some(from)),
                    )?;
                    let tell = email_of(db, account.id)?
                        .filter(|on_file| on_file.confirmed)
                        .map(|on_file| on_file.address);
                    return Ok(CodeOutcome::WrongCodeLimitReached { tell });
                }
                return Ok(CodeOutcome::WrongCode);
            };
            let Ok(done) = AwaitingSecondStep::resume(account).finish(proof) else {
                return Ok(CodeOutcome::WrongCode);
            };
            db.prepare("DELETE FROM pending_logins WHERE token_hash = ?1")?
                .execute([&pending_hash])?;
            limits::clear(db, &account_subject(account.id.get()))?;
            limits::clear(db, &code_subject)?;
            let Some(open) = access_ends::check(db, account.id, now)? else {
                access_ends::log_refused(db, account.id, from, now)?;
                return Ok(CodeOutcome::AccessEnded);
            };
            Ok(CodeOutcome::LoggedIn(store_session(
                db, done, open, from, now,
            )?))
        })
        .await
    }

    // ----- sessions -------------------------------------------------------

    /// Who a cookie's token belongs to, if it is still good. Called on every
    /// request.
    pub async fn session_for_token(
        &self,
        token: &str,
        now: i64,
    ) -> Result<Option<Session>, AuthError> {
        self.session_for_fingerprint(secrets::fingerprint(token), now)
            .await
    }

    /// The live session whose token has this fingerprint, if any. Hosted
    /// websites remember which Bottleship login let a visitor in by its
    /// fingerprint (never the token itself), and check it on every request.
    pub async fn session_for_fingerprint(
        &self,
        token_hash: Vec<u8>,
        now: i64,
    ) -> Result<Option<Session>, AuthError> {
        // Usually only a read, alongside everything else (issue #12). The
        // writer is needed only when there is something to write: the
        // once-a-minute "last seen", or ending a session.
        let looked = token_hash.clone();
        let quick = self
            .read(move |db, _| session_if_nothing_to_write(db, &looked, now))
            .await?;
        if let Some(found) = quick {
            return Ok(found);
        }
        self.run(move |db, _| Ok(live_session(db, &token_hash, now)?.map(|live| live.session)))
            .await
    }

    /// Logs out the browser holding this token.
    /// Signs out the browser holding this token, and logs it. (Use
    /// [`Auth::log_out`] instead when a fresh sign-in replaces an old one,
    /// which is not something the person did.)
    pub async fn sign_out(&self, token: &str, from: IpAddr, now: i64) -> Result<(), AuthError> {
        let token_hash = secrets::fingerprint(token);
        self.run(move |db, _| {
            let account: Option<i64> = db
                .prepare("SELECT account_id FROM sessions WHERE token_hash = ?1")?
                .query_row([&token_hash], |row| row.get(0))
                .optional()?;
            db.prepare("DELETE FROM sessions WHERE token_hash = ?1")?
                .execute([&token_hash])?;
            if let Some(account) = account {
                activity::record(
                    db,
                    now,
                    Record::new(Event::SignedOut, Some(AccountId::new(account)), Some(from)),
                )?;
            }
            Ok(())
        })
        .await
    }

    /// Ends the session behind this token without logging it. For when a
    /// new sign-in in the same browser replaces it.
    pub async fn log_out(&self, token: &str) -> Result<(), AuthError> {
        let token_hash = secrets::fingerprint(token);
        self.run(move |db, _| {
            db.prepare("DELETE FROM sessions WHERE token_hash = ?1")?
                .execute([&token_hash])?;
            Ok(())
        })
        .await
    }

    /// The person's logged-in browsers, newest first.
    pub async fn sessions_of(
        &self,
        who: &UserSession,
        now: i64,
    ) -> Result<Vec<SessionInfo>, AuthError> {
        let account = who.account_id().get();
        self.read(move |db, _| {
            let mut statement = db.prepare(
                "SELECT id, created_at, last_seen_at, passed_second_step FROM sessions
                 WHERE account_id = ?1 AND expires_at > ?2 AND last_seen_at > ?3
                 ORDER BY last_seen_at DESC, id DESC",
            )?;
            let rows = statement
                .query_map((account, now, now - SESSION_IDLE_SECONDS), |row| {
                    Ok(SessionInfo {
                        id: row.get(0)?,
                        created_at: row.get(1)?,
                        last_seen_at: row.get(2)?,
                        passed_second_step: row.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .await
    }

    /// The person's own details, for their account page. `None` only if the
    /// account was deleted a moment ago.
    pub async fn account_summary(
        &self,
        who: &UserSession,
    ) -> Result<Option<AccountSummary>, AuthError> {
        let id = who.account_id();
        self.read(move |db, _| {
            let external = super::external::service_of(db, id)?;
            let owner = super::directory::name_and_owner(db, id)?.is_some_and(|(_, owner)| owner);
            let Some(row) = account_row_by_id(db, id)? else {
                return Ok(None);
            };
            let (stored_owner, stored_role, stored_rank): (bool, String, String) = db
                .prepare("SELECT owner, role, rank FROM accounts WHERE id = ?1")?
                .query_row([id.get()], |found| {
                    Ok((found.get(0)?, found.get(1)?, found.get(2)?))
                })?;
            let exposure = read_exposure(db)?;
            let second_step_ways = second_step_ways(db, id)?;
            Ok(Some(AccountSummary {
                username: row.username,
                role: row.account.role,
                second_step: row.account.second_step,
                external,
                owner,
                rank: super::Rank::from_columns(stored_owner, &stored_role, &stored_rank),
                may_remove_second_step: super::may_remove_second_step(&row.account, exposure)
                    .is_ok(),
                second_step_ways,
            }))
        })
        .await
    }

    /// True while this person must still choose their own password (an
    /// admin made their account). Every page but the password form and
    /// signing out sends them there until they do.
    pub async fn must_change_password(&self, account: AccountId) -> Result<bool, AuthError> {
        self.read(move |db, _| {
            Ok(db
                .prepare("SELECT must_change_password FROM accounts WHERE id = ?1")?
                .query_row([account.get()], |row| row.get::<_, bool>(0))
                .optional()?
                .unwrap_or(false))
        })
        .await
    }

    /// Which of [`Auth::sessions_of`]'s entries is the browser holding this
    /// token, so the list can say "this browser". Unlike
    /// [`Auth::session_for_token`] it changes nothing.
    pub async fn session_id_of(&self, token: &str, now: i64) -> Result<Option<i64>, AuthError> {
        let token_hash = secrets::fingerprint(token);
        self.read(move |db, _| {
            let id = db
                .prepare(
                    "SELECT id FROM sessions
                     WHERE token_hash = ?1 AND expires_at > ?2 AND last_seen_at > ?3",
                )?
                .query_row((&token_hash, now, now - SESSION_IDLE_SECONDS), |row| {
                    row.get(0)
                })
                .optional()?;
            Ok(id)
        })
        .await
    }

    /// Logs out one of the person's own browsers. Returns false if that
    /// session isn't theirs (or is already gone).
    pub async fn log_out_one(
        &self,
        who: &UserSession,
        session_id: i64,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let id = who.account_id();
        self.run(move |db, _| {
            let removed = db
                .prepare("DELETE FROM sessions WHERE id = ?1 AND account_id = ?2")?
                .execute((session_id, id.get()))?;
            if removed > 0 {
                activity::record(
                    db,
                    now,
                    Record::new(Event::SignedOutOtherBrowser, Some(id), Some(from)),
                )?;
            }
            Ok(removed > 0)
        })
        .await
    }

    /// Logs the person out everywhere, this browser included.
    pub async fn log_out_everywhere(
        &self,
        who: &UserSession,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let id = who.account_id();
        self.run(move |db, _| {
            end_all_sessions(db, id.get())?;
            activity::record(
                db,
                now,
                Record::new(Event::SignedOutEverywhere, Some(id), Some(from)),
            )?;
            Ok(())
        })
        .await
    }

    // ----- two-factor set-up ---------------------------------------------

    /// Begins two-factor set-up for someone already logged in. Nothing is
    /// switched on until [`Auth::confirm_second_step`] sees a correct code.
    pub async fn start_second_step(
        &self,
        who: &UserSession,
        now: i64,
    ) -> Result<SetUpStart, AuthError> {
        let account = who.account_id();
        self.run(move |db, key| start_set_up(db, key, account, now))
            .await
    }

    /// The set-up this person started and hasn't finished, with the same key
    /// as before. After a mistyped code the screen shows the key again, and
    /// starting over would give a new one, leaving the one already typed into
    /// their app useless. Changes nothing. Unconfirmed set-ups expire after
    /// [`PENDING_LOGIN_SECONDS`].
    pub async fn second_step_in_progress(
        &self,
        who: &UserSession,
        now: i64,
    ) -> Result<Option<SetUpDetails>, AuthError> {
        let account = who.account_id();
        self.read(move |db, key| set_up_in_progress(db, key, account, now))
            .await
    }

    /// Like [`Auth::second_step_in_progress`], for an admin who is being
    /// stopped at login to set two-factor up.
    pub async fn second_step_in_progress_at_login(
        &self,
        pending: &str,
        now: i64,
    ) -> Result<Option<SetUpDetails>, AuthError> {
        let pending_hash = secrets::fingerprint(pending);
        self.read(move |db, key| {
            let Some(account) = pending_account(db, &pending_hash, "set_up", now)? else {
                return Ok(None);
            };
            set_up_in_progress(db, key, account.id, now)
        })
        .await
    }

    /// Finishes set-up for someone already logged in, rotates this browser's
    /// session token (invalidating the old `token_hash`), and moves the new
    /// session up to "passed a second step". `token` is that browser's
    /// current session token.
    pub async fn confirm_second_step(
        &self,
        token: &str,
        typed: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<SetUpConfirm<LoggedIn>, AuthError> {
        let token_hash = secrets::fingerprint(token);
        let typed = typed.to_string();
        self.run(move |db, key| {
            let Some(live) = live_session(db, &token_hash, now)? else {
                return Ok(SetUpConfirm::NothingToConfirm);
            };
            let account = live.account;
            let (proof, recovery_codes) =
                match confirm_set_up(db, key, account.id, &typed, from, now)? {
                    Confirmed::Yes {
                        proof,
                        recovery_codes,
                    } => (proof, recovery_codes),
                    Confirmed::No(outcome) => return Ok(outcome.into()),
                };
            let session = match live.session {
                Session::Admin(admin) => match admin.with_second_step(proof) {
                    Ok(stronger) => Session::TwoStepAdmin(stronger),
                    Err(_) => return Ok(SetUpConfirm::NothingToConfirm),
                },
                other => other,
            };
            // A new token, but the old session's times: setting up two-factor
            // must not restart the fresh-sign-in window or the session's
            // maximum life. `confirmed_at` is left behind, so "Confirm it's
            // you" is asked again.
            // (Read first: `gate_hash` is unique, so the old row must go before
            // the new one is added.)
            let (created_at, expires_at, gate_hash): (i64, i64, Option<Vec<u8>>) = db
                .prepare(
                    "SELECT created_at, expires_at, gate_hash FROM sessions WHERE token_hash = ?1",
                )?
                .query_row([&token_hash], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?;
            let new_token = secrets::new_token()?;
            db.prepare("DELETE FROM sessions WHERE token_hash = ?1")?
                .execute([&token_hash])?;
            // Other browsers signed in with only the password end too, as
            // when the password changes: a session someone else opened before
            // two-factor was on mustn't outlive it (audit 2026-11-30, #390).
            db.prepare("DELETE FROM sessions WHERE account_id = ?1")?
                .execute([account.id.get()])?;
            db.prepare(
                "INSERT INTO sessions
                     (token_hash, account_id, passed_second_step, created_at, last_seen_at,
                      expires_at, gate_hash)
                 VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6)",
            )?
            .execute((
                secrets::fingerprint(&new_token),
                account.id.get(),
                created_at,
                now,
                expires_at,
                gate_hash,
            ))?;
            Ok(SetUpConfirm::Done {
                result: LoggedIn {
                    token: new_token,
                    session,
                },
                recovery_codes,
            })
        })
        .await
    }

    /// Begins set-up for an admin who was stopped at login because Bottleship is
    /// online and they have no two-factor yet.
    pub async fn start_second_step_at_login(
        &self,
        pending: &str,
        now: i64,
    ) -> Result<SetUpStart, AuthError> {
        let pending_hash = secrets::fingerprint(pending);
        self.run(move |db, key| {
            let Some(account) = pending_account(db, &pending_hash, "set_up", now)? else {
                return Ok(SetUpStart::Expired);
            };
            start_set_up(db, key, account.id, now)
        })
        .await
    }

    /// Finishes that set-up, which also finishes the login.
    pub async fn confirm_second_step_at_login(
        &self,
        pending: &str,
        typed: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<SetUpConfirm<LoggedIn>, AuthError> {
        let pending_hash = secrets::fingerprint(pending);
        let typed = typed.to_string();
        self.run(move |db, key| {
            let Some(account) = pending_account(db, &pending_hash, "set_up", now)? else {
                return Ok(SetUpConfirm::NothingToConfirm);
            };
            let (proof, recovery_codes) =
                match confirm_set_up(db, key, account.id, &typed, from, now)? {
                    Confirmed::Yes {
                        proof,
                        recovery_codes,
                    } => (proof, recovery_codes),
                    Confirmed::No(outcome) => return Ok(outcome.into()),
                };
            let Ok(done) = SecondStepSetUpRequired::resume(account).finish(proof) else {
                return Ok(SetUpConfirm::NothingToConfirm);
            };
            db.prepare("DELETE FROM pending_logins WHERE token_hash = ?1")?
                .execute([&pending_hash])?;
            limits::clear(db, &account_subject(account.id.get()))?;
            // Only admins set up two-factor at sign-in, and admins never
            // run out of access: a failed check is a bug, not a visitor.
            let Some(open) = access_ends::check(db, account.id, now)? else {
                return Err(AuthError::Interrupted);
            };
            // Sessions opened before two-factor was on end (#390).
            db.prepare("DELETE FROM sessions WHERE account_id = ?1")?
                .execute([account.id.get()])?;
            Ok(SetUpConfirm::Done {
                result: store_session(db, done, open, from, now)?,
                recovery_codes,
            })
        })
        .await
    }

    /// Switches a person's own two-factor off. Being logged in isn't enough:
    /// the password must be typed again (the Organizr flaw). An admin can't
    /// do this while Bottleship is online.
    pub async fn remove_second_step(
        &self,
        who: &UserSession,
        password: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<RemoveOutcome, AuthError> {
        enum Before {
            Outcome(RemoveOutcome),
            /// The stored hash, and the try already counted for it.
            Check(String, [i64; 2]),
        }

        let id = who.account_id();
        let before = self
            .run(move |db, _| {
                let Some(row) = account_row_by_id(db, id)? else {
                    return Ok(Before::Outcome(RemoveOutcome::NotSetUp));
                };
                if row.account.second_step == SecondStep::NotSetUp {
                    return Ok(Before::Outcome(RemoveOutcome::NotSetUp));
                }
                if let Err(refused) = may_remove_second_step(&row.account, read_exposure(db)?) {
                    return Ok(Before::Outcome(RemoveOutcome::Refused(refused)));
                }
                if let Some(wait_seconds) = address_wait(db, from, now)? {
                    return Ok(Before::Outcome(RemoveOutcome::TooManyTries {
                        wait_seconds,
                    }));
                }
                let charged = charge_failures(db, id, from, now)?;
                Ok(Before::Check(row.password_hash, charged))
            })
            .await?;

        let (stored, charged) = match before {
            Before::Outcome(outcome) => return Ok(outcome),
            Before::Check(stored, charged) => (stored, charged),
        };
        let typed = password.to_string();
        let matches = self
            .hash_work(move || password::password_matches(&stored, &typed))
            .await?;

        self.run(move |db, _| {
            if !matches {
                // Already counted, before the password was checked.
                return Ok(RemoveOutcome::WrongPassword);
            }
            refund_failures(db, charged)?;
            // Checked again: Bottleship may have gone online in the meantime.
            let Some(account) = account_by_id(db, id)? else {
                return Ok(RemoveOutcome::NotSetUp);
            };
            if let Err(refused) = may_remove_second_step(&account, read_exposure(db)?) {
                return Ok(RemoveOutcome::Refused(refused));
            }
            forget_second_step(db, id.get())?;
            activity::record(
                db,
                now,
                Record::new(Event::TwoFactorOff, Some(id), Some(from)),
            )?;
            downgrade_without_second_step(db, id.get())?;
            Ok(RemoveOutcome::Removed)
        })
        .await
    }

    /// Changes a person's own password. Being signed in isn't enough: the
    /// current password must be typed too, so someone at an unlocked
    /// computer can't lock the owner out. Afterwards every other browser is
    /// signed out (the one holding `token` stays in), in case the old
    /// password was known to someone else.
    pub async fn change_password(
        &self,
        who: &UserSession,
        token: &str,
        current: &str,
        new: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<PasswordChangeOutcome, AuthError> {
        enum Before {
            Outcome(PasswordChangeOutcome),
            /// The stored hash, and the try already counted for it.
            Check(String, [i64; 2]),
        }

        let id = who.account_id();
        let new = new.to_string();
        let new_for_rules = new.clone();
        let before = self
            .run(move |db, _| {
                let Some(row) = account_row_by_id(db, id)? else {
                    return Ok(Before::Outcome(PasswordChangeOutcome::WrongPassword));
                };
                if let Err(refused) = password::check_new_password(&row.username, &new_for_rules) {
                    return Ok(Before::Outcome(PasswordChangeOutcome::Refused(refused)));
                }
                if let Some(wait_seconds) = address_wait(db, from, now)? {
                    return Ok(Before::Outcome(PasswordChangeOutcome::TooManyTries {
                        wait_seconds,
                    }));
                }
                let charged = charge_failures(db, id, from, now)?;
                Ok(Before::Check(row.password_hash, charged))
            })
            .await?;
        let (stored, charged) = match before {
            Before::Outcome(outcome) => return Ok(outcome),
            Before::Check(stored, charged) => (stored, charged),
        };

        let typed = current.to_string();
        let checked = stored.clone();
        let matches = self
            .hash_work(move || password::password_matches(&checked, &typed))
            .await?;
        if !matches {
            // Already counted, before the password was checked.
            return Ok(PasswordChangeOutcome::WrongPassword);
        }
        self.run(move |db, _| Ok(refund_failures(db, charged)?))
            .await?;
        if current == new {
            return Ok(PasswordChangeOutcome::SameAsCurrent);
        }

        let hash = self
            .hash_work(move || password::hash_password(&new))
            .await??;
        let keep = secrets::fingerprint(token);
        self.run(move |db, _| {
            // The hashing took a while. If an admin gave this person a new
            // password meanwhile (signing this browser out), the password
            // typed is no longer theirs: the reset must win.
            let still_signed_in: bool = db
                .prepare(
                    "SELECT EXISTS (SELECT 1 FROM sessions WHERE account_id = ?1 AND token_hash = ?2)",
                )?
                .query_row((id.get(), &keep), |row| row.get(0))?;
            if !still_signed_in {
                return Ok(PasswordChangeOutcome::WrongPassword);
            }
            let changed = db
                .prepare(
                    "UPDATE accounts SET password_hash = ?1, must_change_password = 0
                     WHERE id = ?2 AND password_hash = ?3",
                )?
                .execute((&hash, id.get(), &stored))?;
            if changed == 0 {
                return Ok(PasswordChangeOutcome::WrongPassword);
            }
            db.prepare("DELETE FROM sessions WHERE account_id = ?1 AND token_hash != ?2")?
                .execute((id.get(), &keep))?;
            limits::clear(db, &account_subject(id.get()))?;
            // The wrong-code count goes too (#498): a new password ends
            // whatever a stranger knew.
            limits::clear(db, &limits::code_subject(id.get()))?;
            activity::record(
                db,
                now,
                Record::new(Event::PasswordChanged, Some(id), Some(from)),
            )?;
            Ok(PasswordChangeOutcome::Changed)
        })
        .await
    }

    /// Gives someone a new password that Bottleship makes, for when they forgot
    /// theirs. Any admin can do it for anyone, whatever state the account
    /// is in (2026-11-14), except for themselves: their own is changed on
    /// the account page. The person is signed out everywhere and must choose
    /// their own password at their next sign-in; their two-factor stays.
    pub async fn reset_password(
        &self,
        who: &AdminSession,
        target: AccountId,
        from: IpAddr,
        now: i64,
    ) -> Result<PasswordResetOutcome, AuthError> {
        if target == who.account_id() {
            return Ok(PasswordResetOutcome::IsYou);
        }
        let temporary = secrets::temporary_password().map_err(|_| AuthError::Random)?;
        let for_hash = temporary.clone();
        let hash = self
            .hash_work(move || password::hash_password(&for_hash))
            .await??;
        let actor = who.account_id();
        let done = self
            .run(move |db, _| {
                let Some(row) = account_row_by_id(db, target)? else {
                    return Ok(Some(PasswordResetOutcome::Gone));
                };
                if super::directory::outranks(db, target, actor)? {
                    return Ok(Some(PasswordResetOutcome::Outranked));
                }
                if let Some(service) = super::external::service_of(db, target)? {
                    return Ok(Some(PasswordResetOutcome::External(service)));
                }
                let entry = Record::new(Event::PasswordReset, Some(actor), Some(from))
                    .subject(&row.username);
                put_temporary_password(db, target, &hash, now, entry)?;
                Ok(None)
            })
            .await?;
        Ok(done.unwrap_or(PasswordResetOutcome::Done { temporary }))
    }

    /// For when nobody can sign in as an admin (the only admin forgot their
    /// password): gives `username` a new password Bottleship makes, exactly as
    /// [`Auth::reset_password`] does, with no actor in the log.
    ///
    /// **Only the `bottleship` command run on the server itself may call this.**
    /// It asks for no proof, on the grounds that anyone who can run commands
    /// on the server already controls Bottleship; the linter keeps it away from
    /// web pages (see `clippy.toml`).
    pub async fn reset_password_from_server_shell(
        &self,
        username: &str,
        now: i64,
    ) -> Result<ServerReset, AuthError> {
        let key = username_key(username.trim());
        let temporary = secrets::temporary_password().map_err(|_| AuthError::Random)?;
        let for_hash = temporary.clone();
        let hash = self
            .hash_work(move || password::hash_password(&for_hash))
            .await??;
        let done = self
            .run(move |db, _| {
                let Some(row) = account_by_key(db, &key)? else {
                    return Ok(Some(ServerReset::NoSuchAccount));
                };
                if let Some(service) = super::external::service_of(db, row.account.id)? {
                    return Ok(Some(ServerReset::External(service)));
                }
                let entry = Record::new(Event::PasswordReset, None, None).subject(&row.username);
                put_temporary_password(db, row.account.id, &hash, now, entry)?;
                Ok(None)
            })
            .await?;
        Ok(done.unwrap_or(ServerReset::Reset { temporary }))
    }

    /// For an admin locked out with everyone else at their address (five
    /// wrong tries by anyone sharing it): lifts the block on that address, or
    /// on every address with `None`. Returns how many were lifted.
    ///
    /// Like the two-factor reset, it asks for no proof, because anyone who
    /// can run commands on the server already controls Bottleship, and the linter
    /// keeps it away from web pages (see `clippy.toml`).
    pub async fn unblock_from_server_shell(
        &self,
        address: Option<IpAddr>,
        now: i64,
    ) -> Result<usize, AuthError> {
        self.run(move |db, _| {
            let addresses: Vec<String> = match address {
                Some(address) => vec![limits::counted_address(address)],
                None => limits::addresses_with_failures(db, now)?,
            };
            let mut lifted = 0;
            for counted in addresses {
                // Blocked means at the limit, not "has a wrong try on record".
                if limits::blocked_wait(db, &counted, now)?.is_some() {
                    limits::clear_address(db, &counted)?;
                    activity::record(
                        db,
                        now,
                        Record::new(Event::AddressUnblocked, None, None).subject(&counted),
                    )?;
                    lifted += 1;
                }
            }
            Ok(lifted)
        })
        .await
    }

    /// Lifts the guessing block on one account name: the loose per-account
    /// count (50 an hour, from any addresses) and the count kept under the
    /// typed name. Returns false when no account has that name.
    ///
    /// **Only the `bottleship` command run on the server itself may call this**
    /// (see `clippy.toml`): it asks for no proof, like the other lockout
    /// escapes. From the 2026-11-12 build review: a locked-out admin had no
    /// way back but waiting an hour.
    pub async fn unblock_name_from_server_shell(
        &self,
        username: &str,
        now: i64,
    ) -> Result<bool, AuthError> {
        let key = username_key(username.trim());
        let shown = username.trim().to_string();
        self.run(move |db, _| {
            let Some(row) = account_by_key(db, &key)? else {
                return Ok(false);
            };
            db.prepare(
                "DELETE FROM login_failures WHERE subject = ?1 OR subject = ?2 OR subject = ?3",
            )?
            .execute((
                account_subject(row.account.id.get()),
                name_subject(&key),
                limits::code_subject(row.account.id.get()),
            ))?;
            activity::record(
                db,
                now,
                Record::new(Event::AddressUnblocked, None, None)
                    .subject(&format!("account {shown}")),
            )?;
            Ok(true)
        })
        .await
    }

    /// For a locked-out person (lost phone, no recovery codes): removes their
    /// two-factor and logs them out everywhere.
    ///
    /// **Only the `bottleship` command run on the server itself may call this.**
    /// It asks for no proof at all, on the grounds that anyone who can run
    /// commands on the server already controls Bottleship. It must never be
    /// reachable from a web page; the linter blocks calls from anywhere but
    /// the command line (see `clippy.toml`).
    pub async fn reset_second_step_from_server_shell(
        &self,
        username: &str,
        now: i64,
    ) -> Result<ResetOutcome, AuthError> {
        let key = username_key(username.trim());
        self.run(move |db, _| {
            let Some(row) = account_by_key(db, &key)? else {
                return Ok(ResetOutcome::NoSuchAccount);
            };
            let id = row.account.id.get();
            // A passkey is a second step too.
            let had_any: bool = db
                .prepare(
                    "SELECT EXISTS (SELECT 1 FROM second_steps WHERE account_id = ?1)
                         OR EXISTS (SELECT 1 FROM passkeys WHERE account_id = ?1)",
                )?
                .query_row([id], |found| found.get(0))?;
            if !had_any {
                return Ok(ResetOutcome::NotSetUp);
            }
            forget_second_step(db, id)?;
            // Passkeys are a second step too: the server shell resets them all.
            forget_passkeys(db, id)?;
            end_all_sessions(db, id)?;
            // Done by someone at the server itself, so there is no actor
            // and no address; the subject says whose it was.
            activity::record(
                db,
                now,
                Record::new(Event::TwoFactorReset, None, None).subject(&row.username),
            )?;
            db.prepare("DELETE FROM pending_logins WHERE account_id = ?1")?
                .execute([id])?;
            limits::clear(db, &account_subject(id))?;
            limits::clear(db, &limits::code_subject(id))?;
            let tell = email_of(db, row.account.id)?
                .filter(|on_file| on_file.confirmed)
                .map(|on_file| on_file.address);
            Ok(ResetOutcome::Reset { tell })
        })
        .await
    }

    // ----- home network or online ----------------------------------------

    pub async fn exposure(&self) -> Result<Exposure, AuthError> {
        self.read(|db, _| read_exposure(db)).await
    }

    /// Marks Bottleship as online at `domain`. Refused, with the list of who still
    /// needs two-factor, unless every admin has it. Bottleship's own address
    /// becomes the domain, so private websites send visitors there to sign
    /// in.
    pub async fn go_online(
        &self,
        who: &TwoStepAdminSession,
        domain: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<(), Vec<AccountId>>, AuthError> {
        let who = who.as_admin();
        let domain = domain.to_string();
        self.run(move |db, _| {
            if let Err(missing) = may_go_online(&admins_at(db, &domain)?) {
                return Ok(Err(missing));
            }
            write_exposure(db, Exposure::Online)?;
            write_setting(db, super::settings::BOTTLESHIP_ADDRESS_SETTING, &domain)?;
            activity::record_admin_change(db, now, &who, Event::WentOnline, &domain, None, from)?;
            Ok(Ok(()))
        })
        .await
    }

    /// How many admins there are, and the names of those who still need
    /// two-factor before Bottleship can go online at `domain`.
    pub async fn without_two_factor(
        &self,
        domain: &str,
    ) -> Result<(usize, Vec<String>), AuthError> {
        let domain = domain.to_string();
        self.read(move |db, _| {
            let admins = admins_at(db, &domain)?;
            let missing = may_go_online(&admins).err().unwrap_or_default();
            let names = missing
                .into_iter()
                .map(|id| {
                    db.query_row(
                        "SELECT username FROM accounts WHERE id = ?1",
                        [id.get()],
                        |row| row.get(0),
                    )
                })
                .collect::<rusqlite::Result<Vec<String>>>()?;
            Ok((admins.len(), names))
        })
        .await
    }

    /// Marks Bottleship as home-network-only again.
    pub async fn go_home_network_only(
        &self,
        who: &TwoStepAdminSession,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let who = who.as_admin();
        self.run(move |db, _| {
            write_exposure(db, Exposure::HomeNetworkOnly)?;
            activity::record_admin_change(
                db,
                now,
                &who,
                Event::WentHomeNetworkOnly,
                "",
                None,
                from,
            )?;
            Ok(())
        })
        .await
    }

    /// The way back when Caddy, the domain or a certificate is broken and
    /// nobody can reach Bottleship's pages: `bottleship offline` on the server. Asks for
    /// no proof, because anyone who can run commands there already controls
    /// Bottleship. Returns false if Bottleship was already in home-network mode.
    pub async fn go_home_network_from_server_shell(&self, now: i64) -> Result<bool, AuthError> {
        self.run(move |db, _| {
            if read_exposure(db)? == Exposure::HomeNetworkOnly {
                return Ok(false);
            }
            write_exposure(db, Exposure::HomeNetworkOnly)?;
            activity::record(db, now, Record::new(Event::WentHomeNetworkOnly, None, None))?;
            Ok(true)
        })
        .await
    }
}

/// Every admin, with the two-factor they would have at `domain`.
fn admins_at(db: &rusqlite::Connection, domain: &str) -> rusqlite::Result<Vec<Account>> {
    db.prepare(
        "SELECT a.id, a.role,
                EXISTS (SELECT 1 FROM second_steps s
                        WHERE s.account_id = a.id AND s.confirmed_at IS NOT NULL),
                EXISTS (SELECT 1 FROM passkeys p
                        WHERE p.account_id = a.id AND p.domain = ?1)
         FROM accounts a WHERE a.role = 'admin'",
    )?
    .query_map([domain], account_from_row)?
    .collect()
}

mod helpers;
pub(crate) use helpers::downgrade_without_second_step;
pub(super) use helpers::*;
pub use helpers::{login_form, new_account_problems};

#[cfg(test)]
mod tests;
