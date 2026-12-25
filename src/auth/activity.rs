//! The activity log (f11): sign-ins, failed sign-ins, and every change an
//! admin makes, for the admin to read.
//!
//! Entries are written inside the same database transaction as the change
//! they describe, so the log can't miss a change that happened, or show one
//! that didn't. Entries older than the "keep the activity log for" setting
//! are deleted as new ones arrive.
//!
//! What is never written here: passwords, codes, recovery codes, tokens, and
//! a name typed at sign-in that matches no account (people often type their
//! password into the username box by mistake).

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use super::settings::read_site_settings;
use super::{AccountId, AdminSession};

/// What happened. Stored as a fixed word, so the log can be shown in any
/// language later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    SignedIn,
    /// Wrong password for a real account.
    SignInFailed,
    /// Wrong password for a name that has no account. The name is not kept.
    SignInFailedUnknownName,
    /// Wrong two-factor or recovery code at sign-in.
    WrongCode,
    SignedOut,
    /// One of the person's other browsers was signed out from the account page.
    SignedOutOtherBrowser,
    SignedOutEverywhere,
    TwoFactorOn,
    TwoFactorOff,
    /// A passkey added (step 39). The subject is its name.
    PasskeyAdded,
    /// A passkey removed. The subject is its name.
    PasskeyRemoved,
    /// A passkey wasn't accepted (adding, signing in, confirming). The
    /// subject says why.
    PasskeyRefused,
    /// The right password for an admin who signs in with a passkey (step
    /// 39): refused, and worth knowing if it wasn't them.
    PasskeyNeeded,
    /// Removed by the `bottleship reset-two-factor` command on the server.
    TwoFactorReset,
    /// An account reached its limit of wrong two-factor codes in an hour
    /// (#498): the password is known to someone else.
    CodeLimitReached,
    PasswordChanged,
    AccountCreated,
    GroupCreated,
    GroupDeleted,
    /// Someone's group memberships changed. `before` and `after` list them.
    GroupsChanged,
    /// A setting changed. `subject` names it.
    SettingChanged,
    /// A hosted site was added. `subject` is its address.
    SiteAdded,
    /// A new version of a site was uploaded. `after` is its version number.
    SiteUploaded,
    /// A site went back to an earlier version. `before` and `after` are the
    /// version numbers.
    SiteVersionChanged,
    HomeUploaded,
    HomeVersionChanged,
    PageHtmlUploaded,
    PageHtmlVersionChanged,
    OutsideAllowed,
    OutsideStopped,
    /// An admin said members do not use an app, on the privacy notice.
    PrivacyAppMarked,
    /// An admin took that back.
    PrivacyAppUnmarked,
    SiteDeleted,
    /// Who may open a hosted website changed. `before` and `after` say so.
    SiteAccessChanged,
    /// A website moved in the menu, or was hidden from it or shown again.
    /// `after` says which.
    SiteMenuChanged,
    /// An account was deleted. `subject` is its name.
    AccountDeleted,
    /// Someone's rank changed. `before` and `after`.
    RoleChanged,
    /// An admin lifted the block on an address. `subject` is the address.
    AddressUnblocked,
    /// A dashboard was added. `subject` is its name.
    DashboardAdded,
    /// Who may see a dashboard changed, or a tile was added, changed or
    /// deleted. `subject` is its name; `after` says what.
    DashboardChanged,
    /// A search engine was added, changed or removed.
    SearchEnginesChanged,
    DashboardDeleted,
    /// A template page was added. `subject` is its title.
    PageAdded,
    /// A page changed; `before` and `after` say who could see it, when that
    /// changed.
    PageChanged,
    PageDeleted,
    /// Bottleship wrote its Caddy snippet and Caddy reloaded. `subject` is the
    /// domain.
    CaddySent,
    /// Bottleship wrote its Caddy snippet and Caddy checked it, for the owner to
    /// restart Caddy (a plugin that can't reload). `subject` is the domain.
    CaddyWritten,
    /// Caddy refused Bottleship's new snippet and the old file could not be
    /// put back: the new one is still on disk. `subject` is the domain.
    CaddyFileLeft,
    /// Bottleship went online. `subject` is the domain.
    WentOnline,
    /// Bottleship went back to home-network mode (from the screen, or with
    /// `bottleship offline` on the server).
    WentHomeNetworkOnly,
    /// An app was put behind Bottleship's sign-in. `subject` is its address.
    AppAdded,
    /// An app's settings changed. `before` and `after` say who may open it.
    AppChanged,
    /// An admin gave someone a new password. `subject` is their name.
    PasswordReset,
    /// An admin made an invite. `after` says how many days it lasts and how many people may use it.
    InviteMade,
    /// Someone made their account with an invite link. `subject` is their name.
    InviteUsed,
    /// An admin cancelled an invite link before it was used.
    InviteCancelled,
    /// An admin changed a waiting invite (time, people, access, groups, apps, steps).
    InviteEdited,
    /// An admin had an invite emailed. The address is never kept.
    InviteEmailed,
    /// An admin set or changed the backup passphrase (never written here).
    BackupPassphraseSet,
    /// An admin changed the backup schedule. `after` says when, or off.
    BackupScheduleChanged,
    /// An admin made and downloaded a backup.
    BackupDownloaded,
    /// A backup was put in place (no actor: Bottleship was stopped).
    BackupRestored,
    /// An admin connected or changed the mail service. `after` is its server.
    MailSettingsChanged,
    /// An admin sent a test email.
    MailTestSent,
    /// An admin stopped Bottleship sending email.
    MailForgotten,
    /// An address was set on an account (never logged itself). `subject` is whose.
    EmailSet,
    /// An account's address was confirmed by its link.
    EmailConfirmed,
    /// An account's address was removed. `subject` is whose.
    EmailRemoved,
    /// A reset link was emailed to an account's confirmed address.
    PasswordResetAsked,
    /// A password was reset with an emailed link.
    PasswordResetByEmail,
    /// Someone with no email address asked an admin for help. `subject` is the account.
    AdminAlertRaised,
    /// An admin dismissed an alert.
    AdminAlertDismissed,
    /// An admin imported Jellyfin's users. `after` gives the counts.
    JellyfinImported,
    /// An admin connected or changed Jellyfin. `after` is its address.
    JellyfinSettingsChanged,
    /// An admin disconnected Jellyfin.
    JellyfinForgotten,
    AppDeleted,
    /// An admin asked an app to do something from a board. `subject` is the
    /// app and what, `after` "asked", then how it went.
    AppAsked,
    /// An admin imported the people a Plex server is shared with. `after`
    /// gives the counts.
    PlexImported,
    /// An admin connected Plex, or chose its server. `after` is the
    /// server's name.
    PlexSettingsChanged,
    /// An admin disconnected Plex.
    PlexForgotten,
    /// A person added a way to sign in to their account (Jellyfin, Plex or a sign-in service). `after` names it.
    LoginAdded,
    /// A person removed a way to sign in from their account. `before` names it.
    LoginRemoved,
    /// A person whose account came from another service set a Bottleship password.
    PasswordSet,
    /// An admin added a sign-in service, or changed its rules. `after` is its name.
    ProviderAdded,
    /// An admin removed a sign-in service. `before` is its name.
    ProviderRemoved,
    /// An admin changed or removed the site's logo. `after` is its size, or
    /// "none".
    LogoChanged,
    /// An admin added a redirect. `subject` is where it applies, `after` is
    /// "from to to".
    RedirectAdded,
    /// An admin removed a redirect. `subject` is where it applied.
    RedirectRemoved,
    /// A person downloaded their own data.
    DownloadedOwnData,
    /// A person deleted their own account. `subject` is its name.
    DeletedOwnAccount,
    /// An admin posted an announcement. `after` is its message.
    AnnouncementMade,
    /// An admin ended an announcement early. `after` is its message.
    AnnouncementEnded,
    /// An admin deleted an announcement. `after` is its message.
    AnnouncementDeleted,
    /// A notice was also posted on Mastodon. `after` is its message.
    MastodonPosted,
    /// A notice could not be posted on Mastodon. `after` is the reason, then its message.
    MastodonPostFailed,
    /// The Mastodon server for posting was set or removed. `after` says which.
    MastodonChanged,
    /// An admin switched maintenance on. `after` says where.
    MaintenanceOn,
    /// An admin switched maintenance off. `after` says where.
    MaintenanceOff,
    /// An admin changed the check for new Bottleship versions. `after` says how.
    UpdateSettingsChanged,
    /// An admin installed (or replaced) a plugin. The subject is its key,
    /// `after` its version.
    PluginInstalled,
    PluginSwitchedOn,
    /// Also by `bottleship plugin off` on the server (no account).
    PluginSwitchedOff,
    PluginRemoved,
    /// Collections (step 27b). The subject is the collection's name; a row
    /// change never logs the values (the row's versions keep them).
    CollectionAdded,
    CollectionChanged,
    CollectionDeleted,
    CollectionRowChanged,
    /// An admin changed the about text or the rules a new member sees on the
    /// join page. The texts are not kept in the log.
    JoinRulesChanged,
    /// An admin changed the privacy page's own text or its "we sell nothing"
    /// line. The text is not kept in the log.
    PrivacyTextsChanged,
    /// An admin changed where a group's members land after signing in. The
    /// subject is the group's name, `after` the page.
    GroupStartPageChanged,
    /// Right proof of who they are, but their time is up (#315). The subject
    /// is not kept; the actor is the account.
    SignInRefusedAccessEnded,
    /// The job locked a member whose time ran out. No actor.
    AccessEnded,
    /// An admin locked an account by hand.
    AccountLocked,
    /// An admin unlocked an account.
    AccountUnlocked,
    /// An admin changed when an account's access ends. `before` and `after`
    /// say how.
    AccessChanged,
}

/// Every event, for reading stored words back.
pub const ALL: [Event; 115] = [
    Event::SignedIn,
    Event::SignInFailed,
    Event::SignInFailedUnknownName,
    Event::WrongCode,
    Event::SignedOut,
    Event::SignedOutOtherBrowser,
    Event::SignedOutEverywhere,
    Event::TwoFactorOn,
    Event::TwoFactorOff,
    Event::PasskeyAdded,
    Event::PasskeyRemoved,
    Event::PasskeyRefused,
    Event::PasskeyNeeded,
    Event::TwoFactorReset,
    Event::CodeLimitReached,
    Event::PasswordChanged,
    Event::AccountCreated,
    Event::GroupCreated,
    Event::GroupDeleted,
    Event::GroupsChanged,
    Event::SettingChanged,
    Event::SiteAdded,
    Event::SiteUploaded,
    Event::SiteVersionChanged,
    Event::HomeUploaded,
    Event::HomeVersionChanged,
    Event::PageHtmlUploaded,
    Event::PageHtmlVersionChanged,
    Event::OutsideAllowed,
    Event::OutsideStopped,
    Event::PrivacyAppMarked,
    Event::PrivacyAppUnmarked,
    Event::SiteDeleted,
    Event::SiteAccessChanged,
    Event::SiteMenuChanged,
    Event::AccountDeleted,
    Event::RoleChanged,
    Event::AddressUnblocked,
    Event::DashboardAdded,
    Event::DashboardChanged,
    Event::SearchEnginesChanged,
    Event::DashboardDeleted,
    Event::PageAdded,
    Event::PageChanged,
    Event::PageDeleted,
    Event::CaddySent,
    Event::CaddyWritten,
    Event::CaddyFileLeft,
    Event::WentOnline,
    Event::WentHomeNetworkOnly,
    Event::AppAdded,
    Event::AppChanged,
    Event::PasswordReset,
    Event::InviteMade,
    Event::InviteUsed,
    Event::InviteCancelled,
    Event::InviteEdited,
    Event::InviteEmailed,
    Event::BackupPassphraseSet,
    Event::BackupScheduleChanged,
    Event::BackupDownloaded,
    Event::BackupRestored,
    Event::MailSettingsChanged,
    Event::MailTestSent,
    Event::MailForgotten,
    Event::EmailSet,
    Event::EmailConfirmed,
    Event::EmailRemoved,
    Event::PasswordResetAsked,
    Event::PasswordResetByEmail,
    Event::AdminAlertRaised,
    Event::AdminAlertDismissed,
    Event::JellyfinImported,
    Event::JellyfinSettingsChanged,
    Event::JellyfinForgotten,
    Event::AppDeleted,
    Event::AppAsked,
    Event::PlexImported,
    Event::PlexSettingsChanged,
    Event::PlexForgotten,
    Event::LoginAdded,
    Event::LoginRemoved,
    Event::PasswordSet,
    Event::ProviderAdded,
    Event::ProviderRemoved,
    Event::LogoChanged,
    Event::RedirectAdded,
    Event::RedirectRemoved,
    Event::DownloadedOwnData,
    Event::DeletedOwnAccount,
    Event::AnnouncementMade,
    Event::AnnouncementEnded,
    Event::AnnouncementDeleted,
    Event::MastodonPosted,
    Event::MastodonPostFailed,
    Event::MastodonChanged,
    Event::MaintenanceOn,
    Event::MaintenanceOff,
    Event::UpdateSettingsChanged,
    Event::PluginInstalled,
    Event::PluginSwitchedOn,
    Event::PluginSwitchedOff,
    Event::PluginRemoved,
    Event::CollectionAdded,
    Event::CollectionChanged,
    Event::CollectionDeleted,
    Event::CollectionRowChanged,
    Event::JoinRulesChanged,
    Event::PrivacyTextsChanged,
    Event::GroupStartPageChanged,
    Event::SignInRefusedAccessEnded,
    Event::AccessEnded,
    Event::AccountLocked,
    Event::AccountUnlocked,
    Event::AccessChanged,
];

impl Event {
    /// The word stored in the database. Never change one once released: old
    /// entries would no longer be understood. (A full `match`, so a new event
    /// can't be added without its word.)
    pub fn key(self) -> &'static str {
        match self {
            Self::SignedIn => "signed_in",
            Self::SignInFailed => "sign_in_failed",
            Self::SignInFailedUnknownName => "sign_in_failed_unknown_name",
            Self::WrongCode => "wrong_code",
            Self::SignedOut => "signed_out",
            Self::SignedOutOtherBrowser => "signed_out_other_browser",
            Self::SignedOutEverywhere => "signed_out_everywhere",
            Self::TwoFactorOn => "two_factor_on",
            Self::TwoFactorOff => "two_factor_off",
            Self::PasskeyAdded => "passkey_added",
            Self::PasskeyRemoved => "passkey_removed",
            Self::PasskeyRefused => "passkey_refused",
            Self::PasskeyNeeded => "passkey_needed",
            Self::TwoFactorReset => "two_factor_reset",
            Self::CodeLimitReached => "code_limit_reached",
            Self::PasswordChanged => "password_changed",
            Self::AccountCreated => "account_created",
            Self::GroupCreated => "group_created",
            Self::GroupDeleted => "group_deleted",
            Self::GroupsChanged => "groups_changed",
            Self::SettingChanged => "setting_changed",
            Self::SiteAdded => "site_added",
            Self::SiteUploaded => "site_uploaded",
            Self::SiteVersionChanged => "site_version_changed",
            Self::HomeUploaded => "home_uploaded",
            Self::HomeVersionChanged => "home_version_changed",
            Self::PageHtmlUploaded => "page_html_uploaded",
            Self::PageHtmlVersionChanged => "page_html_version_changed",
            Self::OutsideAllowed => "outside_allowed",
            Self::OutsideStopped => "outside_stopped",
            Self::PrivacyAppMarked => "privacy_app_marked",
            Self::PrivacyAppUnmarked => "privacy_app_unmarked",
            Self::SiteDeleted => "site_deleted",
            Self::SiteAccessChanged => "site_access_changed",
            Self::SiteMenuChanged => "site_menu_changed",
            Self::AccountDeleted => "account_deleted",
            Self::RoleChanged => "role_changed",
            Self::AddressUnblocked => "address_unblocked",
            Self::DashboardAdded => "dashboard_added",
            Self::DashboardChanged => "dashboard_changed",
            Self::SearchEnginesChanged => "search_engines_changed",
            Self::DashboardDeleted => "dashboard_deleted",
            Self::PageAdded => "page_added",
            Self::PageChanged => "page_changed",
            Self::PageDeleted => "page_deleted",
            Self::CaddySent => "caddy_sent",
            Self::CaddyWritten => "caddy_written",
            Self::CaddyFileLeft => "caddy_file_left",
            Self::WentOnline => "went_online",
            Self::WentHomeNetworkOnly => "went_home_network_only",
            Self::AppAdded => "app_added",
            Self::AppChanged => "app_changed",
            Self::PasswordReset => "password_reset",
            Self::InviteMade => "invite_made",
            Self::InviteUsed => "invite_used",
            Self::InviteCancelled => "invite_cancelled",
            Self::InviteEdited => "invite_edited",
            Self::InviteEmailed => "invite_emailed",
            Self::BackupPassphraseSet => "backup_passphrase_set",
            Self::BackupScheduleChanged => "backup_schedule_changed",
            Self::BackupDownloaded => "backup_downloaded",
            Self::BackupRestored => "backup_restored",
            Self::MailSettingsChanged => "mail_settings_changed",
            Self::MailTestSent => "mail_test_sent",
            Self::MailForgotten => "mail_forgotten",
            Self::EmailSet => "email_set",
            Self::EmailConfirmed => "email_confirmed",
            Self::EmailRemoved => "email_removed",
            Self::PasswordResetAsked => "password_reset_asked",
            Self::PasswordResetByEmail => "password_reset_by_email",
            Self::AdminAlertRaised => "admin_alert_raised",
            Self::AdminAlertDismissed => "admin_alert_dismissed",
            Self::JellyfinImported => "jellyfin_imported",
            Self::JellyfinSettingsChanged => "jellyfin_settings_changed",
            Self::JellyfinForgotten => "jellyfin_forgotten",
            Self::AppDeleted => "app_deleted",
            Self::AppAsked => "app_asked",
            Self::PlexImported => "plex_imported",
            Self::PlexSettingsChanged => "plex_settings_changed",
            Self::PlexForgotten => "plex_forgotten",
            Self::LoginAdded => "login_added",
            Self::LoginRemoved => "login_removed",
            Self::PasswordSet => "password_set",
            Self::ProviderAdded => "provider_added",
            Self::ProviderRemoved => "provider_removed",
            Self::LogoChanged => "logo_changed",
            Self::RedirectAdded => "redirect_added",
            Self::RedirectRemoved => "redirect_removed",
            Self::DownloadedOwnData => "downloaded_own_data",
            Self::DeletedOwnAccount => "deleted_own_account",
            Self::AnnouncementMade => "announcement_made",
            Self::AnnouncementEnded => "announcement_ended",
            Self::AnnouncementDeleted => "announcement_deleted",
            Self::MastodonPosted => "mastodon_posted",
            Self::MastodonPostFailed => "mastodon_post_failed",
            Self::MastodonChanged => "mastodon_changed",
            Self::MaintenanceOn => "maintenance_on",
            Self::MaintenanceOff => "maintenance_off",
            Self::UpdateSettingsChanged => "update_settings_changed",
            Self::PluginInstalled => "plugin_installed",
            Self::PluginSwitchedOn => "plugin_switched_on",
            Self::PluginSwitchedOff => "plugin_switched_off",
            Self::PluginRemoved => "plugin_removed",
            Self::CollectionAdded => "collection_added",
            Self::CollectionChanged => "collection_changed",
            Self::CollectionDeleted => "collection_deleted",
            Self::CollectionRowChanged => "collection_row_changed",
            Self::JoinRulesChanged => "join_rules_changed",
            Self::PrivacyTextsChanged => "privacy_texts_changed",
            Self::GroupStartPageChanged => "group_start_page_changed",
            Self::SignInRefusedAccessEnded => "sign_in_refused_access_ended",
            Self::AccessEnded => "access_ended",
            Self::AccountLocked => "account_locked",
            Self::AccountUnlocked => "account_unlocked",
            Self::AccessChanged => "access_changed",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        ALL.into_iter().find(|event| event.key() == key)
    }
}

/// One line of the log, as the admin sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityEntry {
    pub id: i64,
    pub at: i64,
    /// The person's name at the time. `None` when nobody was signed in or
    /// named (a failed sign-in with an unknown name, say).
    pub actor_name: Option<String>,
    /// `None` only for an entry written by a newer Bottleship that this one doesn't
    /// know (after going back a version).
    pub event: Option<Event>,
    pub subject: Option<String>,
    pub before: Option<String>,
    pub after: Option<String>,
    pub address: Option<String>,
}

/// What to write.
#[derive(Debug, Clone, Copy)]
pub struct Record<'a> {
    pub actor: Option<AccountId>,
    pub event: Event,
    pub subject: Option<&'a str>,
    pub before: Option<&'a str>,
    pub after: Option<&'a str>,
    pub address: Option<IpAddr>,
}

impl<'a> Record<'a> {
    /// An entry with only an event, an actor and an address.
    pub fn new(event: Event, actor: Option<AccountId>, address: Option<IpAddr>) -> Self {
        Self {
            actor,
            event,
            subject: None,
            before: None,
            after: None,
            address,
        }
    }

    pub fn subject(self, subject: &'a str) -> Self {
        Self {
            subject: Some(subject),
            ..self
        }
    }

    pub fn change(self, before: &'a str, after: &'a str) -> Self {
        Self {
            before: Some(before),
            after: Some(after),
            ..self
        }
    }
}

const DAY_SECONDS: i64 = 24 * 60 * 60;

/// Writes one entry, and deletes entries past the keep-for setting.
pub fn record(db: &Connection, now: i64, entry: Record<'_>) -> rusqlite::Result<()> {
    let actor_name: Option<String> = match entry.actor {
        Some(id) => db
            .prepare("SELECT username FROM accounts WHERE id = ?1")?
            .query_row([id.get()], |row| row.get(0))
            .optional()?,
        None => None,
    };
    db.prepare(
        "INSERT INTO activity (at, actor_id, actor_name, event, subject, before, after, address)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute((
        now,
        entry.actor.map(AccountId::get),
        actor_name,
        entry.event.key(),
        entry.subject,
        entry.before,
        entry.after,
        entry.address.map(|address| address.to_string()),
    ))?;

    tidy(db, now)
}

/// Deletes entries older than the days the site keeps them. Also run hourly,
/// so after a quiet spell old entries (with addresses) don't stay longer
/// than PRIVACY.md says (audit 2026-11-30, #390).
pub fn tidy(db: &Connection, now: i64) -> rusqlite::Result<()> {
    let keep_days = read_site_settings(db, crate::hub_site::HubSiteId::MAIN)?.activity_days;
    db.prepare("DELETE FROM activity WHERE at < ?1")?
        .execute([now - keep_days * DAY_SECONDS])?;
    Ok(())
}

/// Writes an entry for something no signed-in person did (a machine pairing
/// with Bottleship, say), with the address it came from.
pub fn record_system_change(
    db: &Connection,
    now: i64,
    event: Event,
    subject: &str,
    change: (&str, &str),
    from: Option<IpAddr>,
) -> rusqlite::Result<()> {
    record(
        db,
        now,
        Record::new(event, None, from)
            .subject(subject)
            .change(change.0, change.1),
    )
}

/// Writes an entry for a change an admin made elsewhere in Bottleship (a hosted
/// website, say), inside that change's own database transaction. Asking for
/// the [`AdminSession`] means only an admin's own change can be logged, and
/// always under their name.
pub fn record_admin_change(
    db: &Connection,
    now: i64,
    who: &AdminSession,
    event: Event,
    subject: &str,
    change: Option<(&str, &str)>,
    from: IpAddr,
) -> rusqlite::Result<()> {
    let entry = Record::new(event, Some(who.account_id()), Some(from)).subject(subject);
    let entry = match change {
        Some((before, after)) => entry.change(before, after),
        None => entry,
    };
    record(db, now, entry)
}

/// Writes an entry for a change someone signed in made to something they may
/// change without being an admin (a collection's rows), inside that change's
/// own transaction. The caller has checked they may.
pub fn record_change(
    db: &Connection,
    now: i64,
    event: Event,
    who: AccountId,
    from: IpAddr,
    subject: &str,
) -> rusqlite::Result<()> {
    record(
        db,
        now,
        Record::new(event, Some(who), Some(from)).subject(subject),
    )
}

/// Writes an entry for something a script did with an admin token (step 34):
/// logged under the admin who made the token, with the token's name in the
/// subject.
pub fn record_token_use(
    db: &Connection,
    now: i64,
    event: Event,
    made_by: Option<i64>,
    from: IpAddr,
    subject: &str,
    change: Option<(&str, &str)>,
) -> rusqlite::Result<()> {
    let entry = Record::new(event, made_by.map(AccountId::new), Some(from)).subject(subject);
    let entry = match change {
        Some((before, after)) => entry.change(before, after),
        None => entry,
    };
    record(db, now, entry)
}

/// The events that mean a second step failed or was pushed too hard (#498,
/// hardening row 7): a wrong code, a refused passkey, the right password
/// for an admin who needs a passkey, and a code limit reached.
pub const FAILED_SECOND_STEP: [Event; 4] = [
    Event::WrongCode,
    Event::PasskeyRefused,
    Event::PasskeyNeeded,
    Event::CodeLimitReached,
];

/// What the activity page is searched for. Empty: everything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityFilter {
    /// Only what this person did, by the name in the log.
    pub person: Option<String>,
    /// Only entries with these words in them, in any case.
    pub words: Option<String>,
    /// Events whose own words on screen have the words searched for.
    pub events: Vec<Event>,
    /// Only failed second-step tries.
    pub second_step: bool,
}

/// Everyone in the log, by name.
pub(super) fn people(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare(
        "SELECT DISTINCT actor_name FROM activity WHERE actor_name IS NOT NULL
         ORDER BY actor_name COLLATE NOCASE",
    )?
    .query_map([], |row| row.get(0))?
    .collect()
}

/// Events as a list for SQL. Words from `Event::key`: letters and
/// underscores, never quotes.
fn listed(events: &[Event]) -> String {
    events
        .iter()
        .map(|event| format!("'{}'", event.key()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The newest entries first, `limit` at a time. `older_than` continues from
/// the last entry of the previous page.
pub(super) fn read(
    db: &Connection,
    older_than: Option<i64>,
    limit: usize,
    filter: &ActivityFilter,
) -> rusqlite::Result<Vec<ActivityEntry>> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let keep = if filter.second_step {
        format!("AND event IN ({})", listed(&FAILED_SECOND_STEP))
    } else {
        String::new()
    };
    let said = listed(&filter.events);
    let words = filter.words.as_deref().map(str::to_lowercase);
    let mut statement = db.prepare(&format!(
        "SELECT id, at, actor_name, event, subject, before, after, address FROM activity
         WHERE id < ?1 {keep}
           AND (?3 IS NULL OR actor_name = ?3)
           AND (?4 IS NULL OR event IN ({said}) OR instr(lower(
                coalesce(actor_name, '') || ' ' || coalesce(subject, '') || ' ' ||
                coalesce(before, '') || ' ' || coalesce(after, '') || ' ' ||
                coalesce(address, '')), ?4) > 0)
         ORDER BY id DESC LIMIT ?2"
    ))?;
    let given = (
        older_than.unwrap_or(i64::MAX),
        limit,
        &filter.person,
        &words,
    );
    statement
        .query_map(given, |row| {
            let event: String = row.get(3)?;
            Ok(ActivityEntry {
                id: row.get(0)?,
                at: row.get(1)?,
                actor_name: row.get(2)?,
                event: Event::from_key(&event),
                subject: row.get(4)?,
                before: row.get(5)?,
                after: row.get(6)?,
                address: row.get(7)?,
            })
        })?
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    #[test]
    fn old_entries_go_even_when_nothing_new_is_logged() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let day = 24 * 60 * 60;
        record_system_change(
            &db,
            1_000 * day,
            Event::SettingChanged,
            "x",
            ("a", "b"),
            None,
        )
        .unwrap();
        let count = |db: &rusqlite::Connection| -> i64 {
            db.query_row("SELECT count(*) FROM activity", [], |row| row.get(0))
                .unwrap()
        };
        tidy(&db, 1_001 * day).unwrap();
        assert_eq!(count(&db), 1, "still within its days");
        tidy(&db, 2_000 * day).unwrap();
        assert_eq!(
            count(&db),
            0,
            "gone after its days, with nothing new logged (#390)"
        );
    }

    use super::*;

    #[test]
    fn every_event_has_its_own_stored_word() {
        for event in ALL {
            assert_eq!(Event::from_key(event.key()), Some(event));
        }
        let mut keys: Vec<&str> = ALL.iter().map(|event| event.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), ALL.len(), "two events share a stored word");
        assert_eq!(Event::from_key("made_up"), None);
    }
}
