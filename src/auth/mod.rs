//! Who is logged in, and how far through logging in they are (f49).
//!
//! # Rules the compiler enforces
//!
//! Each stage of logging in is its own type, and the only way to get the next
//! one is to go through the step that earns it:
//!
//! ```text
//! PasswordChecked ──next()──┬─► AwaitingSecondStep ──finish(code)──┐
//!                           ├─► SecondStepSetUpRequired ──finish──┤
//!                           └─────────────────────────────────────┴─► LoginComplete ──► Session
//! ```
//!
//! # The policy (decided by 2026-11-10)
//!
//! A second step (two-factor) is suggested when the admin account is made,
//! but not forced, and Bottleship can be used on the home network without one.
//! What it unlocks is going online:
//!
//! - An account that has a second step is always asked for it. Until the
//!   code is given there is no session of any kind.
//! - While Bottleship is on the home network only, an admin without one gets an
//!   [`AdminSession`]: the ordinary admin pages.
//! - Pages that put Bottleship on the internet (connecting a proxy, adding a
//!   domain, the login gate for other apps) ask for a
//!   [`TwoStepAdminSession`], which only a login that passed a second step
//!   earns.
//! - Bottleship can't go online while any admin lacks a second step
//!   ([`may_go_online`]).
//! - Once Bottleship is online, every admin needs one: an admin without it (a
//!   newly made one, say) must set it up before reaching anything, and an
//!   admin can't remove theirs until the online features are switched off
//!   ([`may_remove_second_step`]).
//!
//! Also decided, and built with the pieces they need:
//!
//! - Recovery codes: shown once at set-up, stored only as hashes, each good
//!   for one use in place of a code (with two-factor codes, roadmap step 5).
//! - A locked-out admin's second step can be reset only by a command run on
//!   the server itself, never from a web page (with accounts, roadmap step 4).
//!
//! Nothing outside this folder (`src/auth/`) can create any of these types,
//! because their fields are private and there is no public constructor. Keep
//! it that way: **no `pub(crate)` or `pub(super)` in this file** (a test
//! checks). The files beside this one are the only code that may mint a
//! proof, and they do it only after reading the stored password hash or
//! two-factor secret from the database themselves.
//!
//! The examples below are tests. The ones marked "won't build" pass only if
//! the compiler refuses the code.
//!
//! An admin page takes an [`AdminSession`]:
//!
//! ```
//! use bottleship::auth::AdminSession;
//! use bottleship::web::Routes;
//!
//! async fn page(_who: AdminSession) -> &'static str { "admin" }
//! let _: Routes = Routes::new().admin_get("/admin", page);
//! ```
//!
//! A page that puts Bottleship online takes a [`TwoStepAdminSession`]:
//!
//! ```
//! use bottleship::auth::TwoStepAdminSession;
//! use bottleship::web::Routes;
//!
//! async fn page(_who: TwoStepAdminSession) -> &'static str { "go online" }
//! let _: Routes = Routes::new().two_step_admin_get("/admin/online", page);
//! ```
//!
//! Won't build: an admin who logged in with only a password can't be handed
//! to a page that puts Bottleship online.
//!
//! ```compile_fail
//! use bottleship::auth::AdminSession;
//! use bottleship::web::Routes;
//!
//! async fn page(_who: AdminSession) -> &'static str { "go online" }
//! let _: Routes = Routes::new().two_step_admin_get("/admin/online", page);
//! ```
//!
//! Won't build: someone who has only typed a password, with the second step
//! still to come, can't be handed to an admin page.
//!
//! ```compile_fail
//! use bottleship::auth::AwaitingSecondStep;
//! use bottleship::web::Routes;
//!
//! async fn page(_who: AwaitingSecondStep) -> &'static str { "admin" }
//! let _: Routes = Routes::new().admin_get("/admin", page);
//! ```
//!
//! Won't build: the same for the moment straight after the password check.
//!
//! ```compile_fail
//! use bottleship::auth::PasswordChecked;
//! use bottleship::web::Routes;
//!
//! async fn page(_who: PasswordChecked) -> &'static str { "admin" }
//! let _: Routes = Routes::new().admin_get("/admin", page);
//! ```
//!
//! Won't build: an ordinary member's session is not an admin session.
//!
//! ```compile_fail
//! use bottleship::auth::UserSession;
//! use bottleship::web::Routes;
//!
//! async fn page(_who: UserSession) -> &'static str { "admin" }
//! let _: Routes = Routes::new().admin_get("/admin", page);
//! ```
//!
//! Won't build: the low-power gate session is not an admin session.
//!
//! ```compile_fail
//! use bottleship::auth::GateSession;
//! use bottleship::web::Routes;
//!
//! async fn page(_who: GateSession) -> &'static str { "admin" }
//! let _: Routes = Routes::new().admin_get("/admin", page);
//! ```
//!
//! Won't build: an admin page that doesn't ask who is there.
//!
//! ```compile_fail
//! use bottleship::web::Routes;
//!
//! async fn page() -> &'static str { "admin" }
//! let _: Routes = Routes::new().admin_get("/admin", page);
//! ```
//!
//! Won't build: skipping the second step by going straight from the password
//! check to a finished login. (Asking what comes next does build.)
//!
//! ```
//! use bottleship::auth::{AfterPassword, PasswordChecked};
//!
//! use bottleship::auth::Exposure;
//!
//! fn proper(checked: PasswordChecked) -> AfterPassword {
//!     checked.next(Exposure::HomeNetworkOnly)
//! }
//! ```
//!
//! ```compile_fail
//! use bottleship::auth::{LoginComplete, PasswordChecked};
//!
//! fn shortcut(checked: PasswordChecked) -> LoginComplete { checked.into() }
//! ```
//!
//! Won't build: making up a session, or a "the code was right" proof, by hand.
//! (Making up an [`Account`] description does build; it proves nothing.)
//!
//! ```
//! use bottleship::auth::{Account, AccountId, Role, SecondStep};
//!
//! let _ = Account { id: AccountId::new(1), role: Role::Admin, second_step: SecondStep::NotSetUp, has_passkey: false };
//! ```
//!
//! ```compile_fail
//! use bottleship::auth::{AccountId, AdminSession};
//!
//! let _ = AdminSession { account: AccountId::new(1) };
//! ```
//!
//! ```compile_fail
//! use bottleship::auth::{AccountId, TwoStepAdminSession};
//!
//! let _ = TwoStepAdminSession { account: AccountId::new(1) };
//! ```
//!
//! ```compile_fail
//! use bottleship::auth::{AccountId, CodeAccepted};
//!
//! let _ = CodeAccepted { account: AccountId::new(1) };
//! ```
//!
//! # What the compiler can't check
//!
//! Rules stored as data ("group X may see page Y") change while Bottleship runs, so
//! a wrong one builds fine. Those need ordinary tests and review.
//!
//! The same goes for where a request comes from. Refusing visitors from
//! outside the home network while no second step is set up reads each
//! request, so it is ordinary code with ordinary tests (`crate::net`, applied
//! by the gate in `crate::web`).

mod access_ends;
mod activity;
mod branding;
pub mod co_admin;
mod directory;
mod email;
mod external;
pub mod identity;
mod importing;
mod invites;
pub mod limits;
mod links;
mod looks;
pub mod new_place;
mod own_data;
mod passkeys;
mod password;
mod plugins;
mod secrets;
mod service;
mod settings;
pub mod setup_code;
mod shell;
mod templates;
pub mod theme_downloads;
mod totp;
mod whats_new;

pub use access_ends::{ACCESS_DAYS_MAX, AccessAction, LockReason, access_ended, keep_watching};
pub use activity::ALL as ALL_EVENTS;
pub use activity::tidy as tidy_activity;
pub use activity::{
    ActivityEntry, ActivityFilter, Event, Record, record, record_admin_change, record_change,
    record_system_change, record_token_use,
};
pub use branding::{Logo, LogoRefused, MAX_LOGO_BYTES};
pub use co_admin::{co_admin_name, is_owner, tell_admin};
pub use directory::{
    AccountChange, AccountListing, BlockedAddress, EmailOnFile, GroupId, GroupInfo,
    GroupNameRefused, MAX_GROUP_NAME_CHARS, NewGroupOutcome, Rank, may_act_on,
};
pub use email::{
    AdminAlert, AlertAsked, CONFIRM_LINK_SECONDS, EmailChange, EmailConfirmed, EmailForRefused,
    LinkReset, OwnEmailRefused, RESET_LINK_SECONDS, ResetAsked,
};
pub use external::{JellyfinLogin, PlexLogin, Service};
pub use importing::{ImportReport, ImportStage};
pub use invites::{
    INVITE_DAYS_DEFAULT, INVITE_DAYS_MAX, InviteCheck, InviteEdit, InviteEdited, InviteEnd,
    InviteId, InviteInfo, InviteJoin, InviteLike, InviteOpened, JoinOutcome, NEVER_EXPIRES,
    NewInvite, NewInviteOutcome, UsedInviteInfo,
};
pub use limits::{
    CODE_MEMORY, CODES_BEFORE_EMAIL, FIRST_CODE_WAIT, FORGOT_PER_ADDRESS,
    FORGOT_PER_ADDRESS_AND_ACCOUNT, FREE_WRONG_CODES, HOME_PER_ACCOUNT, LONGEST_CODE_WAIT, Limit,
    Limits, STRICT_SETTING, code_wait_after, counted_address, home_gets_higher_account_limit,
    invite_name_limit, limits, read_counted_address, record_failure, wait_needed,
};
pub use links::{
    CodeProof, FRESH_SIGN_IN_SECONDS, FirstPassword, JellyfinLink, LinkOutcome, PlexLink, Proof,
    ProviderLogin, UnlinkOutcome, WayIn, Ways,
};
pub use looks::{BackgroundChange, LookChoice, PackageInfo, PersonalLook, Picture};
pub use own_data::{DOWNLOAD_DISPOSITION, DOWNLOAD_TYPE, OwnDelete};
pub use passkeys::{
    Added as PasskeyAdded, MAX_NAME as PASSKEY_NAME_MAX, MAX_PASSKEYS, PasskeyListed,
    Removed as PasskeyRemoved, Started as PasskeyStarted,
};
pub use password::{
    MAX_PASSWORD_BYTES, MIN_PASSWORD_CHARS, PasswordRefused, hash_password, password_matches,
};
pub use plugins::{
    InstallRefused, Installed, PluginInfo, PluginTemplate, STAGED_SECONDS, TemplateContent,
};
pub use secrets::{
    BackupSealer, CheckSealer, CloudflareSealer, GitSealer, JellyfinSealer, KEY_FILE, KeyError,
    MailSealer, MapShareSealer, PiholeSealer, PlexSealer, ProviderSealer, RandomUnavailable,
    SecretKey, TEMPORARY_PASSWORD_CHARS, TraefikSealer, WidgetSealer, fingerprint, hex,
    invite_code_shown, new_token, random_bytes, random_password, temporary_password,
};
pub use shell::{
    DEFAULT_TAGLINE, IconRefused, MAX_ICON_BYTES, TAGLINE_MAX, TaglineRefused, ViewMode, ViewPrefs,
    clean_tagline, icon_kind,
};
pub use templates::{MAX_DIMMING, MAX_TEMPLATES, NewTemplate, Template, TemplateRefused};

/// The one-way fingerprint Bottleship stores in place of a login token (see
/// [`Auth::session_for_fingerprint`]).
pub fn session_fingerprint(token: &str) -> Vec<u8> {
    secrets::fingerprint(token)
}
pub use service::{
    AccountSummary, Auth, AuthError, CodeOutcome, HashingGate, LoggedIn, LoginOutcome,
    MAX_USERNAME_CHARS, NewAccountOutcome, PENDING_LOGIN_SECONDS, PasswordChangeOutcome,
    PasswordResetOutcome, RemoveOutcome, ResetOutcome, SESSION_IDLE_SECONDS, SESSION_MAX_SECONDS,
    ServerReset, SessionInfo, SetUpConfirm, SetUpDetails, SetUpStart, SpacesAllowed,
    UsernameRefused, forget_old_rows, keep_tidy, login_form, new_account_problems,
};
pub use settings::{
    ACTIVITY_DAY_CHOICES, DEFAULT_ACTIVITY_DAYS, DEFAULT_HOME_TILES, DEFAULT_SITE_NAME,
    DEFAULT_TIME_ZONE, HOME_WELCOME_MAX_CHARS, HomeSettings, Look, MAX_SIGN_IN_MESSAGE_CHARS,
    SITE_DESCRIPTION_MAX, SITE_NAME_MAX, SettingsRefused, SiteSettings, check as check_settings,
    time_zone, time_zones,
};
pub use shell::icon_downloads_on_in;
pub use totp::{RECOVERY_CODE_COUNT, TotpSecret};

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};

/// The number that identifies an account. Knowing it proves nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AccountId(i64);

impl AccountId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Admin,
    Member,
}

/// Whether the account has a second login step (such as authenticator codes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondStep {
    SetUp,
    NotSetUp,
}

/// What logging in needs to know about an account. Plain data read from the
/// database; anyone may build one, and it grants nothing by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Account {
    pub id: AccountId,
    pub role: Role,
    /// The authenticator code (TOTP).
    pub second_step: SecondStep,
    /// A passkey made for Bottleship's current domain (step 39): two steps
    /// in one, so it stands in for the code where a second step is required.
    pub has_passkey: bool,
}

/// Whether this Bottleship has been put on the internet through its own screens.
///
/// Bottleship only knows what it was told (a domain was added, a proxy connected).
/// It can't see a router port forwarded by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exposure {
    HomeNetworkOnly,
    Online,
}

/// What must happen after a correct password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextStep {
    /// Ask for the second-step code.
    AskForCode,
    /// The account has no second step yet and must set one up before going on.
    SetUpSecondStepFirst,
    /// An online admin whose second step is a passkey (no code): the
    /// password alone never signs them in, and never lets a new code be set
    /// up (that would let a stolen password replace the passkey).
    UsePasskey,
    /// Nothing more is needed; the login is complete.
    Finish,
}

/// Bottleship's policy for what follows a correct password.
///
/// This is the one place that decides it. The types below then make sure the
/// decision can't be skipped.
pub fn next_step_after_password(account: &Account, exposure: Exposure) -> NextStep {
    // Decided on 2026-11-10. An account that has a second step is
    // always asked for it. Without one, a password is enough on the home
    // network; once Bottleship is online an admin must set one up first, so no
    // password-only admin exists on an internet-facing Bottleship.
    match (account.second_step, account.role, exposure) {
        (SecondStep::SetUp, _, _) => NextStep::AskForCode,
        (SecondStep::NotSetUp, Role::Admin, Exposure::Online) if account.has_passkey => {
            NextStep::UsePasskey
        }
        (SecondStep::NotSetUp, Role::Admin, Exposure::Online) => NextStep::SetUpSecondStepFirst,
        (SecondStep::NotSetUp, _, _) => NextStep::Finish,
    }
}

/// May Bottleship be put online? Only when every admin has a second step. On a
/// "no", the answer lists the admins who still need one.
///
/// Pass every account, or just the admins; members don't count either way.
pub fn may_go_online(accounts: &[Account]) -> Result<(), Vec<AccountId>> {
    let missing: Vec<AccountId> = accounts
        .iter()
        .filter(|account| account.role == Role::Admin)
        .filter(|account| account.second_step == SecondStep::NotSetUp && !account.has_passkey)
        .map(|account| account.id)
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing)
    }
}

/// Why a second step can't be removed right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalRefused {
    /// Bottleship is online and this is an admin. The online features must be
    /// switched off first, or the lock on them would only work once.
    SwitchOffOnlineFeaturesFirst,
}

/// May this account remove its second step? An admin may not while Bottleship is
/// online. (This covers the rule only; proving it's really them asking is
/// the caller's job.)
pub fn may_remove_second_step(account: &Account, exposure: Exposure) -> Result<(), RemovalRefused> {
    match (account.role, exposure) {
        // An admin online keeps a second step: the code, or a passkey.
        (Role::Admin, Exposure::Online) if !account.has_passkey => {
            Err(RemovalRefused::SwitchOffOnlineFeaturesFirst)
        }
        _ => Ok(()),
    }
}

/// The server's rule for pages that need a second step (#412, the owner approved
/// 2026-12-03), from `BOTTLESHIP_SECOND_STEP`. Only in the environment, never
/// in the database or a settings page, so a taken-over admin session can't
/// change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SecondStepRule {
    /// `required` (the default): those pages need a sign-in with a second
    /// step, always.
    #[default]
    Required,
    /// `not-at-home`: an admin signed in with a password alone may open
    /// them too, but only from the home network, and only while Bottleship
    /// is not online. Online, this is ignored.
    NotAtHome,
}

impl SecondStepRule {
    /// The value as written in `BOTTLESHIP_SECOND_STEP`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::NotAtHome => "not-at-home",
        }
    }

    /// Reads `BOTTLESHIP_SECOND_STEP`; empty means the default.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "" | "required" => Some(Self::Required),
            "not-at-home" => Some(Self::NotAtHome),
            _ => None,
        }
    }
}

/// The session a request goes on with, under [`SecondStepRule`]. The one
/// place the rule is applied, per request (so a laptop that leaves home
/// loses it at once): an admin's password-only session counts as two-step
/// only with `not-at-home`, from home, while Bottleship isn't online. Every
/// other session is handed back as it was.
pub fn under_second_step_rule(
    session: Session,
    rule: SecondStepRule,
    exposure: Exposure,
    at_home: bool,
) -> Session {
    match (session, rule, exposure, at_home) {
        (Session::Admin(admin), SecondStepRule::NotAtHome, Exposure::HomeNetworkOnly, true) => {
            Session::TwoStepAdmin(TwoStepAdminSession {
                account: admin.account,
            })
        }
        (session, _, _, _) => session,
    }
}

/// Proof that the right password was just typed for this account. Nothing more.
#[derive(Debug)]
pub struct PasswordChecked {
    account: Account,
}

impl PasswordChecked {
    /// Only the password check itself may call this (`service.rs`).
    fn for_account(account: Account) -> Self {
        Self { account }
    }

    pub fn account_id(&self) -> AccountId {
        self.account.id
    }

    /// Applies the policy and hands back the only thing that may happen next.
    pub fn next(self, exposure: Exposure) -> AfterPassword {
        let account = self.account;
        match next_step_after_password(&account, exposure) {
            NextStep::AskForCode => AfterPassword::CodeNeeded(AwaitingSecondStep { account }),
            NextStep::SetUpSecondStepFirst => {
                AfterPassword::SetUpNeeded(SecondStepSetUpRequired { account })
            }
            NextStep::UsePasskey => AfterPassword::PasskeyNeeded,
            NextStep::Finish => AfterPassword::Complete(LoginComplete {
                account,
                passed_second_step: false,
            }),
        }
    }
}

#[derive(Debug)]
pub enum AfterPassword {
    CodeNeeded(AwaitingSecondStep),
    SetUpNeeded(SecondStepSetUpRequired),
    /// Only a passkey finishes this sign-in (see [`NextStep::UsePasskey`]).
    PasskeyNeeded,
    Complete(LoginComplete),
}

/// Password typed, second-step code still owed. Can't open any page.
#[derive(Debug)]
pub struct AwaitingSecondStep {
    account: Account,
}

impl AwaitingSecondStep {
    /// Picks a half-finished login back up when the code arrives in a later
    /// request. Only for the code that just read it from the database.
    fn resume(account: Account) -> Self {
        Self { account }
    }

    pub fn account_id(&self) -> AccountId {
        self.account.id
    }

    /// Completes the login. The proof must be for this same account; on a
    /// mismatch the half-finished login is handed back unchanged.
    pub fn finish(self, proof: CodeAccepted) -> Result<LoginComplete, Self> {
        if proof.account == self.account.id {
            Ok(LoginComplete {
                account: self.account,
                passed_second_step: true,
            })
        } else {
            Err(self)
        }
    }
}

/// Password typed on an online Bottleship by an admin with no second step. Can't
/// open any page except setting one up.
#[derive(Debug)]
pub struct SecondStepSetUpRequired {
    account: Account,
}

impl SecondStepSetUpRequired {
    /// Like [`AwaitingSecondStep::resume`], for a login stopped at set-up.
    fn resume(account: Account) -> Self {
        Self { account }
    }

    pub fn account_id(&self) -> AccountId {
        self.account.id
    }

    /// Setting up ends with a correct code from the new device, which is the
    /// same proof as an ordinary second step.
    pub fn finish(self, proof: CodeAccepted) -> Result<LoginComplete, Self> {
        if proof.account == self.account.id {
            Ok(LoginComplete {
                account: Account {
                    second_step: SecondStep::SetUp,
                    ..self.account
                },
                passed_second_step: true,
            })
        } else {
            Err(self)
        }
    }
}

/// Proof that a correct second-step code (or, later, an unused recovery
/// code) was just entered for an account.
#[derive(Debug)]
pub struct CodeAccepted {
    account: AccountId,
}

impl CodeAccepted {
    /// Only the code check itself may call this (`service.rs`).
    fn for_account(account: AccountId) -> Self {
        Self { account }
    }
}

/// A passkey sign-in checked out (step 39): the device checked its owner
/// (user verification is required), so it is both steps in one. Made only
/// in `passkeys.rs`, after webauthn-rs accepted the answer.
#[derive(Debug)]
pub struct PasskeyAccepted {
    account: Account,
}

impl PasskeyAccepted {
    fn for_account(account: Account) -> Self {
        Self { account }
    }

    pub fn account_id(&self) -> AccountId {
        self.account.id
    }

    pub fn finish(self) -> LoginComplete {
        LoginComplete {
            account: self.account,
            passed_second_step: true,
        }
    }
}

/// Every step the policy asked for has been passed.
#[derive(Debug)]
pub struct LoginComplete {
    account: Account,
    passed_second_step: bool,
}

impl LoginComplete {
    pub fn account_id(&self) -> AccountId {
        self.account.id
    }

    /// The session this login earns. The account's role picks the kind, and
    /// an admin gets the stronger kind only if this login passed a second step.
    pub fn into_session(self) -> Session {
        let account = self.account.id;
        match (self.account.role, self.passed_second_step) {
            (Role::Admin, true) => Session::TwoStepAdmin(TwoStepAdminSession { account }),
            (Role::Admin, false) => Session::Admin(AdminSession { account }),
            (Role::Member, _) => Session::Member(UserSession { account }),
        }
    }
}

/// A finished login, as stored with each request once sessions exist
/// (roadmap step 5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Session {
    TwoStepAdmin(TwoStepAdminSession),
    Admin(AdminSession),
    Member(UserSession),
}

impl Session {
    /// Whose login this is.
    pub fn account_id(&self) -> AccountId {
        match self {
            Self::TwoStepAdmin(session) => session.account_id(),
            Self::Admin(session) => session.account_id(),
            Self::Member(session) => session.account_id(),
        }
    }
}

/// An admin whose login passed a second step. Pages that put Bottleship on the
/// internet ask for this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwoStepAdminSession {
    account: AccountId,
}

impl TwoStepAdminSession {
    pub fn account_id(&self) -> AccountId {
        self.account
    }

    /// May do what any admin may. There is no way back up without a code.
    pub fn as_admin(&self) -> AdminSession {
        AdminSession {
            account: self.account,
        }
    }
}

/// A logged-in admin. Ordinary admin pages ask for this. It may have been
/// earned with a password alone, so it can't open the pages that put Bottleship
/// online.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminSession {
    account: AccountId,
}

impl AdminSession {
    pub fn account_id(&self) -> AccountId {
        self.account
    }

    /// The way up: a correct code for this same account, which is how
    /// setting up a second step while logged in ends. On a mismatch the
    /// session is handed back unchanged.
    pub fn with_second_step(self, proof: CodeAccepted) -> Result<TwoStepAdminSession, Self> {
        if proof.account == self.account {
            Ok(TwoStepAdminSession {
                account: self.account,
            })
        } else {
            Err(self)
        }
    }

    /// An admin may do what a member may. There is no way back up.
    pub fn as_member(&self) -> UserSession {
        UserSession {
            account: self.account,
        }
    }
}

/// A fully logged-in person, admin or not. Members-only pages ask for this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSession {
    account: AccountId,
}

impl UserSession {
    pub fn account_id(&self) -> AccountId {
        self.account
    }
}

/// The low-power session behind the login gate for other apps (roadmap
/// step 11). It only answers "may this person through?", and it can't be
/// turned into any other session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateSession {
    account: AccountId,
}

impl GateSession {
    pub fn account_id(&self) -> AccountId {
        self.account
    }
}

/// Why a page that asks who is there refused to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessDenied {
    /// Nobody is logged in.
    SignInRequired,
    /// Someone is logged in, but this page isn't for them.
    NotAllowed,
    /// An admin is logged in, but this page needs a login with a second step.
    SecondStepRequired,
}

impl IntoResponse for AccessDenied {
    /// A page that says what is wrong and where to go next, with the status
    /// code that matters to anything that is not a person's browser (401 or
    /// 403).
    fn into_response(self) -> Response {
        crate::web::pages::common::denied_page(self)
    }
}

/// The session attached to this request, if any. The gate in `crate::web`
/// attaches one when the request carries a live login cookie; with none, every
/// page that asks who is there answers "sign in".
fn session_of(parts: &Parts) -> Option<&Session> {
    parts.extensions.get::<Session>()
}

impl<S: Send + Sync> FromRequestParts<S> for TwoStepAdminSession {
    type Rejection = AccessDenied;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        match session_of(parts) {
            Some(Session::TwoStepAdmin(admin)) => Ok(admin.clone()),
            Some(Session::Admin(_)) => Err(AccessDenied::SecondStepRequired),
            Some(Session::Member(_)) => Err(AccessDenied::NotAllowed),
            None => Err(AccessDenied::SignInRequired),
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for AdminSession {
    type Rejection = AccessDenied;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        match session_of(parts) {
            Some(Session::TwoStepAdmin(admin)) => Ok(admin.as_admin()),
            Some(Session::Admin(admin)) => Ok(admin.clone()),
            Some(Session::Member(_)) => Err(AccessDenied::NotAllowed),
            None => Err(AccessDenied::SignInRequired),
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for UserSession {
    type Rejection = AccessDenied;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        match session_of(parts) {
            Some(Session::TwoStepAdmin(admin)) => Ok(admin.as_admin().as_member()),
            Some(Session::Admin(admin)) => Ok(admin.as_member()),
            Some(Session::Member(member)) => Ok(member.clone()),
            None => Err(AccessDenied::SignInRequired),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    use super::*;
    use crate::web::Routes;

    #[test]
    fn a_passkey_stands_in_for_the_code_where_a_second_step_is_needed() {
        let admin_with_passkey = Account {
            has_passkey: true,
            ..account(Role::Admin, SecondStep::NotSetUp)
        };
        assert!(may_go_online(std::slice::from_ref(&admin_with_passkey)).is_ok());
        assert!(may_remove_second_step(&admin_with_passkey, Exposure::Online).is_ok());
        let admin_without = account(Role::Admin, SecondStep::NotSetUp);
        assert!(may_go_online(std::slice::from_ref(&admin_without)).is_err());
        let admin_code_only = account(Role::Admin, SecondStep::SetUp);
        assert!(may_remove_second_step(&admin_code_only, Exposure::Online).is_err());
        // A password alone never signs in an online admin whose second step
        // is a passkey, nor lets a new code be set up in its place.
        assert_eq!(
            next_step_after_password(&admin_with_passkey, Exposure::Online),
            NextStep::UsePasskey
        );
        let done = PasskeyAccepted::for_account(admin_with_passkey).finish();
        assert!(done.passed_second_step, "a passkey is both steps");
    }

    fn account(role: Role, second_step: SecondStep) -> Account {
        Account {
            id: AccountId::new(7),
            role,
            second_step,
            has_passkey: false,
        }
    }

    #[test]
    fn nothing_here_is_visible_to_the_rest_of_bottleship_only() {
        // `pub(crate)` or `pub(super)` would let other parts of Bottleship build
        // these types while the "won't build" examples above still passed.
        let source = include_str!("mod.rs");
        let needle_crate = ["pub", "(crate)"].concat();
        let needle_super = ["pub", "(super)"].concat();
        for line in source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
        {
            assert!(!line.contains(&needle_crate), "{line}");
            assert!(!line.contains(&needle_super), "{line}");
        }
    }

    const EVERYWHERE: [Exposure; 2] = [Exposure::HomeNetworkOnly, Exposure::Online];

    #[test]
    fn an_account_with_a_second_step_is_always_asked_for_the_code() {
        for exposure in EVERYWHERE {
            for role in [Role::Admin, Role::Member] {
                let checked = PasswordChecked::for_account(account(role, SecondStep::SetUp));
                assert!(matches!(
                    checked.next(exposure),
                    AfterPassword::CodeNeeded(_)
                ));
            }
        }
    }

    #[test]
    fn on_the_home_network_an_account_with_no_second_step_finishes_with_the_password() {
        for role in [Role::Admin, Role::Member] {
            let checked = PasswordChecked::for_account(account(role, SecondStep::NotSetUp));
            assert!(matches!(
                checked.next(Exposure::HomeNetworkOnly),
                AfterPassword::Complete(_)
            ));
        }
    }

    #[test]
    fn online_a_password_alone_never_finishes_an_admin_login() {
        for second_step in [SecondStep::SetUp, SecondStep::NotSetUp] {
            let checked = PasswordChecked::for_account(account(Role::Admin, second_step));
            assert!(!matches!(
                checked.next(Exposure::Online),
                AfterPassword::Complete(_)
            ));
        }
    }

    #[test]
    fn online_an_admin_with_no_second_step_must_set_one_up_first() {
        let checked = PasswordChecked::for_account(account(Role::Admin, SecondStep::NotSetUp));
        let AfterPassword::SetUpNeeded(setting_up) = checked.next(Exposure::Online) else {
            panic!("expected to be sent to set up a second step");
        };

        // A code accepted for someone else doesn't finish the set-up.
        let setting_up = setting_up
            .finish(CodeAccepted::for_account(AccountId::new(8)))
            .unwrap_err();

        let done = setting_up
            .finish(CodeAccepted::for_account(AccountId::new(7)))
            .unwrap();
        assert!(matches!(done.into_session(), Session::TwoStepAdmin(_)));
    }

    #[test]
    fn online_a_member_with_no_second_step_still_finishes_with_the_password() {
        let checked = PasswordChecked::for_account(account(Role::Member, SecondStep::NotSetUp));
        assert!(matches!(
            checked.next(Exposure::Online),
            AfterPassword::Complete(_)
        ));
    }

    #[test]
    fn a_password_alone_never_earns_the_two_step_admin_session() {
        // Whatever the account looks like, the only sessions a password can
        // lead to without a code are the ordinary ones.
        for exposure in EVERYWHERE {
            for role in [Role::Admin, Role::Member] {
                for second_step in [SecondStep::SetUp, SecondStep::NotSetUp] {
                    let checked = PasswordChecked::for_account(account(role, second_step));
                    if let AfterPassword::Complete(done) = checked.next(exposure) {
                        assert!(!matches!(done.into_session(), Session::TwoStepAdmin(_)));
                    }
                }
            }
        }
    }

    #[test]
    fn the_second_step_rule_lifts_only_a_home_admin_while_offline() {
        let admin = || {
            Session::Admin(AdminSession {
                account: AccountId::new(1),
            })
        };
        let member = || {
            Session::Member(UserSession {
                account: AccountId::new(2),
            })
        };
        let lifted = |session: &Session| matches!(session, Session::TwoStepAdmin(_));
        for rule in [SecondStepRule::Required, SecondStepRule::NotAtHome] {
            for exposure in [Exposure::HomeNetworkOnly, Exposure::Online] {
                for at_home in [true, false] {
                    let after = under_second_step_rule(admin(), rule, exposure, at_home);
                    let expected = rule == SecondStepRule::NotAtHome
                        && exposure == Exposure::HomeNetworkOnly
                        && at_home;
                    assert_eq!(lifted(&after), expected, "{rule:?} {exposure:?} {at_home}");
                    if !expected {
                        assert_eq!(after, admin());
                    }
                    // A member never becomes an admin, and a two-step admin
                    // stays one.
                    assert_eq!(
                        under_second_step_rule(member(), rule, exposure, at_home),
                        member()
                    );
                    let two_step = Session::TwoStepAdmin(TwoStepAdminSession {
                        account: AccountId::new(1),
                    });
                    assert_eq!(
                        under_second_step_rule(two_step.clone(), rule, exposure, at_home),
                        two_step
                    );
                }
            }
        }
    }

    #[test]
    fn the_second_step_rule_reads_only_its_two_names() {
        assert_eq!(SecondStepRule::parse(""), Some(SecondStepRule::Required));
        assert_eq!(
            SecondStepRule::parse("required"),
            Some(SecondStepRule::Required)
        );
        assert_eq!(
            SecondStepRule::parse(" not-at-home "),
            Some(SecondStepRule::NotAtHome)
        );
        for bad in ["off", "no", "Not-At-Home", "not_at_home", "false"] {
            assert_eq!(SecondStepRule::parse(bad), None, "{bad}");
        }
        assert_eq!(SecondStepRule::default(), SecondStepRule::Required);
    }

    #[test]
    fn bottleship_may_go_online_only_when_every_admin_has_a_second_step() {
        let admin_with = Account {
            id: AccountId::new(1),
            role: Role::Admin,
            second_step: SecondStep::SetUp,
            has_passkey: false,
        };
        let admin_without = Account {
            id: AccountId::new(2),
            role: Role::Admin,
            second_step: SecondStep::NotSetUp,
            has_passkey: false,
        };
        let member_without = Account {
            id: AccountId::new(3),
            role: Role::Member,
            second_step: SecondStep::NotSetUp,
            has_passkey: false,
        };

        assert_eq!(may_go_online(&[admin_with, member_without]), Ok(()));
        assert_eq!(
            may_go_online(&[admin_with, admin_without, member_without]),
            Err(vec![AccountId::new(2)])
        );
        // No admins at all means nobody could have asked; still not a "no".
        assert_eq!(may_go_online(&[]), Ok(()));
    }

    #[test]
    fn an_admin_cannot_remove_their_second_step_while_bottleship_is_online() {
        let admin = account(Role::Admin, SecondStep::SetUp);
        let member = account(Role::Member, SecondStep::SetUp);

        assert_eq!(
            may_remove_second_step(&admin, Exposure::Online),
            Err(RemovalRefused::SwitchOffOnlineFeaturesFirst)
        );
        assert_eq!(
            may_remove_second_step(&admin, Exposure::HomeNetworkOnly),
            Ok(())
        );
        for exposure in EVERYWHERE {
            assert_eq!(may_remove_second_step(&member, exposure), Ok(()));
        }
    }

    #[test]
    fn a_logged_in_admin_moves_up_only_with_a_code_for_their_own_account() {
        let checked = PasswordChecked::for_account(account(Role::Admin, SecondStep::NotSetUp));
        let AfterPassword::Complete(done) = checked.next(Exposure::HomeNetworkOnly) else {
            panic!("expected the login to be complete");
        };
        let Session::Admin(admin) = done.into_session() else {
            panic!("expected an ordinary admin session");
        };

        let admin = admin
            .with_second_step(CodeAccepted::for_account(AccountId::new(8)))
            .unwrap_err();
        let stronger = admin
            .with_second_step(CodeAccepted::for_account(AccountId::new(7)))
            .unwrap();
        assert_eq!(stronger.account_id(), AccountId::new(7));
    }

    #[test]
    fn the_right_code_completes_the_login_with_the_matching_session() {
        let checked = PasswordChecked::for_account(account(Role::Admin, SecondStep::SetUp));
        let AfterPassword::CodeNeeded(waiting) = checked.next(Exposure::HomeNetworkOnly) else {
            panic!("expected to be asked for a code");
        };
        let done = waiting
            .finish(CodeAccepted::for_account(AccountId::new(7)))
            .unwrap();
        assert!(matches!(done.into_session(), Session::TwoStepAdmin(_)));

        let checked = PasswordChecked::for_account(account(Role::Member, SecondStep::SetUp));
        let AfterPassword::CodeNeeded(waiting) = checked.next(Exposure::HomeNetworkOnly) else {
            panic!("expected to be asked for a code");
        };
        let done = waiting
            .finish(CodeAccepted::for_account(AccountId::new(7)))
            .unwrap();
        assert!(matches!(done.into_session(), Session::Member(_)));
    }

    #[test]
    fn a_code_accepted_for_someone_else_completes_nothing() {
        let checked = PasswordChecked::for_account(account(Role::Admin, SecondStep::SetUp));
        let AfterPassword::CodeNeeded(waiting) = checked.next(Exposure::HomeNetworkOnly) else {
            panic!("expected to be asked for a code");
        };
        let still_waiting = waiting
            .finish(CodeAccepted::for_account(AccountId::new(8)))
            .unwrap_err();
        assert_eq!(still_waiting.account_id(), AccountId::new(7));
    }

    #[test]
    fn a_member_login_never_becomes_an_admin_session() {
        for second_step in [SecondStep::SetUp, SecondStep::NotSetUp] {
            for passed_second_step in [true, false] {
                let done = LoginComplete {
                    account: account(Role::Member, second_step),
                    passed_second_step,
                };
                assert!(matches!(done.into_session(), Session::Member(_)));
            }
        }
    }

    async fn admin_page(who: AdminSession) -> String {
        format!("admin {}", who.account_id().get())
    }

    async fn go_online_page(who: TwoStepAdminSession) -> String {
        format!("online {}", who.account_id().get())
    }

    async fn members_page(who: UserSession) -> String {
        format!("member {}", who.account_id().get())
    }

    async fn status_for(session: Option<Session>, path: &str) -> StatusCode {
        let app = Routes::new()
            .admin_get("/admin", admin_page)
            .two_step_admin_get("/admin/online", go_online_page)
            .member_get("/members", members_page)
            .into_router();
        let mut request = Request::get(path).body(Body::empty()).unwrap();
        if let Some(session) = session {
            request.extensions_mut().insert(session);
        }
        app.oneshot(request).await.unwrap().status()
    }

    fn two_step_admin() -> Session {
        Session::TwoStepAdmin(TwoStepAdminSession {
            account: AccountId::new(3),
        })
    }

    fn admin() -> Session {
        Session::Admin(AdminSession {
            account: AccountId::new(1),
        })
    }

    fn member() -> Session {
        Session::Member(UserSession {
            account: AccountId::new(2),
        })
    }

    #[tokio::test]
    async fn go_online_pages_open_only_for_admins_who_passed_a_second_step() {
        let path = "/admin/online";
        assert_eq!(
            status_for(Some(two_step_admin()), path).await,
            StatusCode::OK
        );
        assert_eq!(status_for(Some(admin()), path).await, StatusCode::FORBIDDEN);
        assert_eq!(
            status_for(Some(member()), path).await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(status_for(None, path).await, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn admin_pages_open_only_for_admins() {
        assert_eq!(
            status_for(Some(two_step_admin()), "/admin").await,
            StatusCode::OK
        );
        assert_eq!(status_for(Some(admin()), "/admin").await, StatusCode::OK);
        assert_eq!(
            status_for(Some(member()), "/admin").await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(status_for(None, "/admin").await, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn member_pages_open_for_anyone_logged_in() {
        assert_eq!(
            status_for(Some(two_step_admin()), "/members").await,
            StatusCode::OK
        );
        assert_eq!(status_for(Some(admin()), "/members").await, StatusCode::OK);
        assert_eq!(status_for(Some(member()), "/members").await, StatusCode::OK);
        assert_eq!(status_for(None, "/members").await, StatusCode::UNAUTHORIZED);
    }
}
