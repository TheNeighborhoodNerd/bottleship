//! What the admin backend reads and changes (f09, f42, f10, f11): the list
//! of accounts, groups and who is in them, the site settings, and the
//! activity log.
//!
//! Every function that shows or changes something takes an
//! [`AdminSession`], so only code that holds proof of a signed-in admin can
//! call it. Each change is written to the activity log in the same database
//! transaction as the change itself.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use super::activity::{self, ActivityEntry, ActivityFilter, Event, Record};
use super::limits;
use super::service::{AuthError, role_text};
use super::settings::{
    self, ACTIVITY_DAYS_SETTING, CUSTOM_CSS_SETTING, HomeSettings, SITE_NAME_SETTING,
    SettingsRefused, SiteSettings, TIME_ZONE_SETTING,
};
use super::{AccountId, AdminSession, Auth, Role, SecondStep};

/// Longest group name, in characters.
pub const MAX_GROUP_NAME_CHARS: usize = 40;

/// The number that identifies a group. Knowing it proves nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GroupId(i64);

impl GroupId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// A group, as the admin pages list it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupInfo {
    pub id: GroupId,
    pub name: String,
    pub members: usize,
}

/// Where someone stands, using Organizr's names. Higher ranks come first:
/// `Rank::Admin > Rank::CoAdmin > ... > Rank::User`.
///
/// Admin and Co-Admin are admins (they open the admin pages); the rest are
/// signed-in people at three levels, which websites can be limited by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rank {
    /// The person who installed Bottleship. There is exactly one.
    Admin,
    /// Any other admin: everything the Admin can do, except remove,
    /// demote or reset the password of the Admin.
    CoAdmin,
    SuperUser,
    PowerUser,
    User,
}

impl Rank {
    /// The ranks someone can be given (never the Admin, of whom there is one).
    pub const GIVEN: [Rank; 4] = [Rank::CoAdmin, Rank::SuperUser, Rank::PowerUser, Rank::User];

    /// 0 for the Admin, then counting down the ladder.
    fn level(self) -> u8 {
        match self {
            Self::Admin => 0,
            Self::CoAdmin => 1,
            Self::SuperUser => 2,
            Self::PowerUser => 3,
            Self::User => 4,
        }
    }

    /// True if this rank is `other` or higher.
    pub fn at_least(self, other: Rank) -> bool {
        self.level() <= other.level()
    }

    /// The word stored for a signed-in (non-admin) rank, and in forms.
    pub fn key(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::CoAdmin => "co_admin",
            Self::SuperUser => "super_user",
            Self::PowerUser => "power_user",
            Self::User => "user",
        }
    }

    pub fn from_key(key: &str) -> Option<Rank> {
        [
            Self::Admin,
            Self::CoAdmin,
            Self::SuperUser,
            Self::PowerUser,
            Self::User,
        ]
        .into_iter()
        .find(|rank| rank.key() == key)
    }

    /// The name as Organizr shows it (for the activity log).
    pub fn name(self) -> &'static str {
        match self {
            Self::Admin => "Admin",
            Self::CoAdmin => "Co-Admin",
            Self::SuperUser => "Super User",
            Self::PowerUser => "Power User",
            Self::User => "User",
        }
    }

    pub(super) fn role(self) -> Role {
        match self {
            Self::Admin | Self::CoAdmin => Role::Admin,
            _ => Role::Member,
        }
    }

    /// A signed-in (non-admin) rank's stored word; admins store 'user'.
    pub(super) fn member_key(self) -> &'static str {
        match self {
            Self::SuperUser | Self::PowerUser => self.key(),
            _ => "user",
        }
    }

    /// From the stored columns.
    pub(super) fn from_columns(owner: bool, role: &str, member_rank: &str) -> Rank {
        if owner {
            Self::Admin
        } else if role == role_text(Role::Admin) {
            Self::CoAdmin
        } else {
            match member_rank {
                "super_user" => Self::SuperUser,
                "power_user" => Self::PowerUser,
                _ => Self::User,
            }
        }
    }
}

/// An account, as the admin pages list it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountListing {
    pub id: AccountId,
    pub username: String,
    pub role: Role,
    pub rank: Rank,
    pub second_step: SecondStep,
    /// The groups this account is in, by name order.
    pub groups: Vec<GroupInfo>,
    /// THE admin: the person who installed Bottleship.
    pub owner: bool,
    /// Still has the starting password an admin gave them.
    pub must_change_password: bool,
    /// Their email address, if they have one (it is optional).
    pub email: Option<EmailOnFile>,
    /// Signs in with Jellyfin (step 17) or Plex (step 18): the password is
    /// theirs, not Bottleship's.
    pub external: Option<super::Service>,
    /// When a member's access ends, if it does (#315). Never set for an admin.
    pub access_until: Option<i64>,
    /// When and why the account was locked.
    pub locked: Option<(i64, super::LockReason)>,
    /// When the account was made (seconds). Two accounts that were given the same number or name
    /// one after the other differ here.
    pub created_at: i64,
}

/// An account's email address, and whether its link was opened yet. Only a
/// confirmed address gets password-reset links (E1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailOnFile {
    pub address: String,
    pub confirmed: bool,
}

/// An address stopped by too many wrong tries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedAddress {
    pub address: String,
    /// Seconds until the block lifts by itself.
    pub wait_seconds: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountChange {
    Done,
    /// Already gone.
    Gone,
    /// THE admin can't be removed or made a member.
    IsOwner,
    /// Admins can't delete or demote themselves here (it would be too easy
    /// to lock everyone out by a slip).
    IsYou,
    /// Only THE Admin acts on a Co-Admin (2026-11-16, issue #14), and
    /// nobody acts on a higher rank.
    Outranked,
    /// Admins never run out of access, so nothing about it is changed for one.
    IsAdmin,
    /// A locked account can't be made a Co-Admin: unlock it first.
    IsLocked,
    /// Access is given for 1 to 3650 days.
    BadDays,
    /// It can't be unlocked this way: its time ran out (give more time or
    /// remove the end), or it isn't locked.
    CantUnlock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupNameRefused {
    Empty,
    TooLong,
    /// Line breaks and other invisible control characters.
    BadCharacters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewGroupOutcome {
    Created(GroupId),
    NameTaken,
    NameRefused(GroupNameRefused),
}

/// The same as `trim`, then the rules for a group name.
fn check_group_name(name: &str) -> Result<&str, GroupNameRefused> {
    let name = name.trim();
    if name.is_empty() {
        return Err(GroupNameRefused::Empty);
    }
    if name.chars().count() > MAX_GROUP_NAME_CHARS {
        return Err(GroupNameRefused::TooLong);
    }
    if name.chars().any(char::is_control) {
        return Err(GroupNameRefused::BadCharacters);
    }
    Ok(name)
}

impl Auth {
    // ----- settings -------------------------------------------------------

    /// What `/` shows each kind of person, and Bottleship Home's text.
    /// Anyone may read them: the front door uses them for every visitor.
    pub async fn home_settings(&self) -> Result<HomeSettings, AuthError> {
        let site = self.site();
        self.read(move |db, _| Ok(settings::read_home(db, site)?))
            .await
    }

    /// Saves the Home settings, logging each that changed. The caller has
    /// checked the values are ones it understands.
    pub async fn set_home_settings(
        &self,
        who: &AdminSession,
        wanted: HomeSettings,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let site = self.site();
        let actor = who.account_id();
        self.run(move |db, _| {
            let old = settings::read_home(db, site)?;
            for ((key, before), after) in settings::HOME_KEYS
                .iter()
                .zip(old.values())
                .zip(wanted.values())
            {
                if before != after {
                    settings::write_site_value(db, site, key, after)?;
                    activity::record(
                        db,
                        now,
                        Record::new(Event::SettingChanged, Some(actor), Some(from))
                            .subject(key)
                            .change(before, after),
                    )?;
                }
            }
            Ok(())
        })
        .await
    }

    /// Whether nobody has chosen a homepage yet: none is picked for anyone
    /// signed in, and the choices were never saved as they are.
    pub async fn homepage_unchosen(&self) -> Result<bool, AuthError> {
        let site = self.site();
        self.read(move |db, _| {
            Ok(
                settings::read_site_value(db, site, settings::HOME_CHOSEN_KEY)?.is_none()
                    && !settings::read_home(db, site)?.homepage_was_tended(),
            )
        })
        .await
    }

    /// An admin saved the homepage choices: Home stops asking.
    pub async fn homepage_chosen(&self, _who: &AdminSession) -> Result<(), AuthError> {
        let site = self.site();
        self.run(move |db, _| {
            settings::write_site_value(db, site, settings::HOME_CHOSEN_KEY, "1")?;
            Ok(())
        })
        .await
    }

    /// The admin's message on the sign-in screen. Anyone may read it: it is
    /// shown to people who aren't signed in.
    pub async fn sign_in_message(&self) -> Result<String, AuthError> {
        self.read(move |db, _| Ok(settings::read_sign_in_message(db)?))
            .await
    }

    /// Saves the sign-in message (already checked: at most
    /// [`settings::MAX_SIGN_IN_MESSAGE_CHARS`]), logged as a setting change.
    pub async fn set_sign_in_message(
        &self,
        who: &AdminSession,
        message: String,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let old = settings::read_sign_in_message(db)?;
            if old != message {
                settings::write_value(db, settings::SIGN_IN_MESSAGE_KEY, &message)?;
                activity::record(
                    db,
                    now,
                    Record::new(Event::SettingChanged, Some(actor), Some(from))
                        .subject(settings::SIGN_IN_MESSAGE_KEY),
                )?;
            }
            Ok(())
        })
        .await
    }

    /// The admin's own CSS, if any. Public, like any stylesheet.
    pub async fn custom_css(&self) -> Result<Option<String>, AuthError> {
        let site = self.site();
        self.read(move |db, _| Ok(settings::read_custom_css(db, site)?))
            .await
    }

    /// Saves the admin's own CSS (`None` removes it). The log says how big
    /// it is, not what it says.
    pub async fn set_custom_css(
        &self,
        who: &AdminSession,
        css: Option<String>,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let site = self.site();
        let actor = who.account_id();
        self.run(move |db, _| {
            let size = |css: Option<&str>| match css {
                Some(css) => format!("{} KB", css.len().div_ceil(1024)),
                None => "none".to_string(),
            };
            let before = size(settings::read_custom_css(db, site)?.as_deref());
            settings::write_custom_css(db, site, css.as_deref())?;
            activity::record(
                db,
                now,
                Record::new(Event::SettingChanged, Some(actor), Some(from))
                    .subject(CUSTOM_CSS_SETTING)
                    .change(&before, &size(css.as_deref())),
            )?;
            Ok(())
        })
        .await
    }

    /// The current settings. Anyone may read them: the site name is on
    /// every page, signed in or not.
    pub async fn site_settings(&self) -> Result<SiteSettings, AuthError> {
        let site = self.site();
        self.read(move |db, _| Ok(settings::read_site_settings(db, site)?))
            .await
    }

    /// Saves new settings, and logs each one that changed.
    pub async fn change_settings(
        &self,
        who: &AdminSession,
        wanted: SiteSettings,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<(), Vec<SettingsRefused>>, AuthError> {
        let site = self.site();
        let wanted = match settings::check(&wanted) {
            Ok(wanted) => wanted,
            Err(refused) => return Ok(Err(refused)),
        };
        let actor = who.account_id();
        self.run(move |db, _| {
            // The name follows the same rules as adding or renaming a site
            // (one other site can't have it), so Branding can't get around them.
            if let Err(refused) = crate::hub_site::check_name(db, &wanted.site_name, Some(site))?
                && refused == crate::hub_site::NameRefused::Taken
            {
                return Ok(Err(vec![SettingsRefused::SiteNameTaken]));
            }
            let old = settings::read_site_settings(db, site)?;
            settings::write_site_settings(db, site, &wanted)?;
            let changes = [
                (SITE_NAME_SETTING, old.site_name, wanted.site_name.clone()),
                (
                    settings::SITE_DESCRIPTION_SETTING,
                    old.description,
                    wanted.description.clone(),
                ),
                (
                    ACTIVITY_DAYS_SETTING,
                    old.activity_days.to_string(),
                    wanted.activity_days.to_string(),
                ),
                (TIME_ZONE_SETTING, old.time_zone, wanted.time_zone.clone()),
            ];
            for (name, before, after) in &changes {
                if before != after {
                    activity::record(
                        db,
                        now,
                        Record::new(Event::SettingChanged, Some(actor), Some(from))
                            .subject(name)
                            .change(before, after),
                    )?;
                }
            }
            Ok(Ok(()))
        })
        .await
    }

    /// The address people use to reach Bottleship itself (`192.168.1.5:8585`),
    /// as last seen by an admin. Private websites send visitors there to
    /// sign in. `None` until an admin has opened the admin home.
    pub async fn bottleship_address(&self) -> Result<Option<String>, AuthError> {
        self.read(move |db, _| Ok(settings::read_bottleship_address(db)?))
            .await
    }

    /// Remembers the address an admin is using for Bottleship right now. Only a
    /// plain name or number, with an optional port, is kept.
    pub async fn remember_bottleship_address(
        &self,
        _who: &AdminSession,
        host: &str,
    ) -> Result<(), AuthError> {
        let host = host.trim().to_ascii_lowercase();
        let plain = !host.is_empty()
            && host.len() <= 260
            && host
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".-:[]".contains(&byte));
        if !plain {
            return Ok(());
        }
        if self
            .read(|db, _| Ok(settings::read_bottleship_address(db)?))
            .await?
            .as_deref()
            == Some(host.as_str())
        {
            return Ok(());
        }
        self.run(move |db, _| {
            if settings::read_bottleship_address(db)?.as_deref() != Some(host.as_str()) {
                settings::write_value(db, settings::BOTTLESHIP_ADDRESS_SETTING, &host)?;
            }
            Ok(())
        })
        .await
    }

    // ----- groups ---------------------------------------------------------

    /// Every group, by name.
    pub async fn groups(&self, _who: &AdminSession) -> Result<Vec<GroupInfo>, AuthError> {
        self.read(move |db, _| Ok(all_groups(db)?)).await
    }

    pub async fn create_group(
        &self,
        who: &AdminSession,
        name: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<NewGroupOutcome, AuthError> {
        let name = match check_group_name(name) {
            Ok(name) => name.to_string(),
            Err(refused) => return Ok(NewGroupOutcome::NameRefused(refused)),
        };
        let actor = who.account_id();
        self.run(move |db, _| {
            let key = name.to_lowercase();
            let taken: bool = db
                .prepare("SELECT EXISTS (SELECT 1 FROM groups WHERE name_key = ?1)")?
                .query_row([&key], |row| row.get(0))?;
            if taken {
                return Ok(NewGroupOutcome::NameTaken);
            }
            db.prepare("INSERT INTO groups (name, name_key, created_at) VALUES (?1, ?2, ?3)")?
                .execute((&name, &key, now))?;
            let id = GroupId::new(db.last_insert_rowid());
            activity::record(
                db,
                now,
                Record::new(Event::GroupCreated, Some(actor), Some(from)).subject(&name),
            )?;
            Ok(NewGroupOutcome::Created(id))
        })
        .await
    }

    /// One group, if it exists.
    pub async fn group(
        &self,
        _who: &AdminSession,
        id: GroupId,
    ) -> Result<Option<GroupInfo>, AuthError> {
        self.read(move |db, _| Ok(all_groups(db)?.into_iter().find(|group| group.id == id)))
            .await
    }

    /// Deletes a group. Its members keep their accounts; they just aren't in
    /// it any more. Returns false if it was already gone.
    pub async fn delete_group(
        &self,
        who: &AdminSession,
        id: GroupId,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let name: Option<String> = db
                .prepare("SELECT name FROM groups WHERE id = ?1")?
                .query_row([id.get()], |row| row.get(0))
                .optional()?;
            let Some(name) = name else {
                return Ok(false);
            };
            db.prepare("DELETE FROM groups WHERE id = ?1")?
                .execute([id.get()])?;
            activity::record(
                db,
                now,
                Record::new(Event::GroupDeleted, Some(actor), Some(from)).subject(&name),
            )?;
            Ok(true)
        })
        .await
    }

    // ----- accounts -------------------------------------------------------

    /// Every account, by name, with its groups.
    pub async fn accounts(&self, _who: &AdminSession) -> Result<Vec<AccountListing>, AuthError> {
        self.read(move |db, _| Ok(listings(db, None)?)).await
    }

    pub async fn account(
        &self,
        _who: &AdminSession,
        id: AccountId,
    ) -> Result<Option<AccountListing>, AuthError> {
        self.read(move |db, _| Ok(listings(db, Some(id))?.into_iter().next()))
            .await
    }

    /// Deletes an account: its logins, two-factor and group places go with
    /// it. The activity log keeps the name it had.
    pub async fn delete_account(
        &self,
        who: &AdminSession,
        account: AccountId,
        from: IpAddr,
        now: i64,
    ) -> Result<AccountChange, AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let Some((username, owner)) = name_and_owner(db, account)? else {
                return Ok(AccountChange::Gone);
            };
            if owner {
                return Ok(AccountChange::IsOwner);
            }
            if account == actor {
                return Ok(AccountChange::IsYou);
            }
            if outranks(db, account, actor)? {
                return Ok(AccountChange::Outranked);
            }
            remove_account(db, account)?;
            activity::record(
                db,
                now,
                Record::new(Event::AccountDeleted, Some(actor), Some(from)).subject(&username),
            )?;
            Ok(AccountChange::Done)
        })
        .await
    }

    /// Gives someone a rank: Co-Admin, Super User, Power User or User.
    /// Their open logins follow at once (each request reads it afresh).
    /// Nobody can be made the Admin, the Admin can't be changed, and nobody
    /// changes their own rank.
    pub async fn set_rank(
        &self,
        who: &AdminSession,
        account: AccountId,
        rank: Rank,
        from: IpAddr,
        now: i64,
    ) -> Result<AccountChange, AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let Some((username, owner)) = name_and_owner(db, account)? else {
                return Ok(AccountChange::Gone);
            };
            if owner || rank == Rank::Admin {
                return Ok(AccountChange::IsOwner);
            }
            if account == actor {
                return Ok(AccountChange::IsYou);
            }
            let (role, member_rank): (String, String) = db
                .prepare("SELECT role, rank FROM accounts WHERE id = ?1")?
                .query_row([account.get()], |row| Ok((row.get(0)?, row.get(1)?)))?;
            let before = Rank::from_columns(false, &role, &member_rank);
            if before != rank {
                // Access that ends belongs to members only. Before the role
                // changes (so the database's guard never fires), either way:
                // a promotion drops the end, and a locked account is
                // unlocked first (#315).
                let changes_role = role_text(rank.role()) != role;
                let mut dropped_end = None;
                if changes_role {
                    let had = super::access_ends::state_of(db, account)?;
                    if had.is_some_and(|(_, locked)| locked.is_some()) {
                        return Ok(AccountChange::IsLocked);
                    }
                    dropped_end = had.and_then(|(until, _)| until);
                }
                // Nobody gives a rank above their own, and only THE Admin
                // changes a Co-Admin's.
                if outranks(db, account, actor)? || !outranks_or_equal(db, actor, rank)? {
                    return Ok(AccountChange::Outranked);
                }
                // Only THE Admin makes someone a Co-Admin (2026-11-22, #178).
                if rank == Rank::CoAdmin && !super::co_admin::is_owner(db, actor)? {
                    return Ok(AccountChange::Outranked);
                }
                if changes_role {
                    db.prepare(
                        "UPDATE accounts SET access_until = NULL, access_warned_at = NULL,
                             locked_at = NULL, locked_reason = NULL WHERE id = ?1",
                    )?
                    .execute([account.get()])?;
                    if let Some(until) = dropped_end {
                        activity::record(
                            db,
                            now,
                            Record::new(Event::AccessChanged, Some(actor), Some(from))
                                .subject(&username)
                                .change(
                                    &super::access_ends::end_words(Some(until)),
                                    "no end: made Co-Admin",
                                ),
                        )?;
                    }
                }
                db.prepare("UPDATE accounts SET role = ?1, rank = ?2 WHERE id = ?3")?
                    .execute((role_text(rank.role()), rank.member_key(), account.get()))?;
                activity::record(
                    db,
                    now,
                    Record::new(Event::RoleChanged, Some(actor), Some(from))
                        .subject(&username)
                        .change(before.name(), rank.name()),
                )?;
            }
            Ok(AccountChange::Done)
        })
        .await
    }

    /// Addresses stopped right now by too many wrong passwords, wrong
    /// invite codes, taken usernames tried with an invite, or wrong tokens.
    pub async fn blocked_addresses(
        &self,
        _who: &AdminSession,
        now: i64,
    ) -> Result<Vec<BlockedAddress>, AuthError> {
        self.read(move |db, _| {
            let mut blocked = Vec::new();
            for address in limits::addresses_with_failures(db, now)? {
                if let Some(wait_seconds) = limits::blocked_wait(db, &address, now)? {
                    blocked.push(BlockedAddress {
                        address,
                        wait_seconds,
                    });
                }
            }
            Ok(blocked)
        })
        .await
    }

    /// Lifts the block on an address now (a household locked out by a
    /// child's typing, say), and logs it. Returns false if it wasn't blocked.
    pub async fn unblock_address(
        &self,
        who: &AdminSession,
        address: IpAddr,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let counted = limits::counted_address(address);
            // Blocked means at the limit, not "has a wrong try on record".
            if limits::blocked_wait(db, &counted, now)?.is_none() {
                return Ok(false);
            }
            limits::clear_address(db, &counted)?;
            activity::record(
                db,
                now,
                Record::new(Event::AddressUnblocked, Some(actor), Some(from)).subject(&counted),
            )?;
            Ok(true)
        })
        .await
    }

    /// Puts an account in exactly these groups. Group numbers that don't
    /// exist (deleted a moment ago, or made up) are ignored. Nobody changes
    /// the groups of a higher rank, and only THE Admin those of a Co-Admin
    /// (the same rule as ranks; 2026-11-17 review).
    pub async fn set_account_groups(
        &self,
        who: &AdminSession,
        account: AccountId,
        groups: Vec<GroupId>,
        from: IpAddr,
        now: i64,
    ) -> Result<AccountChange, AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let Some(before) = listings(db, Some(account))?.into_iter().next() else {
                return Ok(AccountChange::Gone);
            };
            if outranks(db, account, actor)? {
                return Ok(AccountChange::Outranked);
            }
            put_in_groups(db, account, &groups)?;
            let Some(after) = listings(db, Some(account))?.into_iter().next() else {
                return Ok(AccountChange::Gone);
            };
            let names = |listing: &AccountListing| {
                listing
                    .groups
                    .iter()
                    .map(|group| group.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let (old, new) = (names(&before), names(&after));
            if old != new {
                activity::record(
                    db,
                    now,
                    Record::new(Event::GroupsChanged, Some(actor), Some(from))
                        .subject(&after.username)
                        .change(&old, &new),
                )?;
            }
            Ok(AccountChange::Done)
        })
        .await
    }

    // ----- activity log ---------------------------------------------------

    /// The newest entries first. `older_than` is the `id` of the last entry
    /// already shown, to read the next page.
    pub async fn activity(
        &self,
        _who: &AdminSession,
        older_than: Option<i64>,
        limit: usize,
    ) -> Result<Vec<ActivityEntry>, AuthError> {
        self.read(move |db, _| {
            Ok(activity::read(
                db,
                older_than,
                limit,
                &ActivityFilter::default(),
            )?)
        })
        .await
    }

    /// Only the entries the activity page is searched for, and everyone in
    /// the log (for its list of people).
    pub async fn activity_found(
        &self,
        _who: &AdminSession,
        older_than: Option<i64>,
        limit: usize,
        filter: ActivityFilter,
    ) -> Result<(Vec<ActivityEntry>, Vec<String>), AuthError> {
        self.read(move |db, _| {
            Ok((
                activity::read(db, older_than, limit, &filter)?,
                activity::people(db)?,
            ))
        })
        .await
    }

    /// Writes an entry for a change an admin made outside the database's
    /// own transactions (the backup settings, a download), under their name.
    pub async fn log_admin_change(
        &self,
        who: &AdminSession,
        event: Event,
        after: Option<String>,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let entry = Record::new(event, Some(actor), Some(from));
            let entry = match &after {
                Some(after) => entry.change("", after),
                None => entry,
            };
            Ok(activity::record(db, now, entry)?)
        })
        .await
    }

    /// Notes that a backup was put in place while Bottleship was stopped. Nobody
    /// was signed in, so there is no actor.
    pub async fn log_backup_restored(&self, now: i64) -> Result<(), AuthError> {
        self.run(move |db, _| {
            Ok(activity::record(
                db,
                now,
                Record::new(Event::BackupRestored, None, None),
            )?)
        })
        .await
    }
}

/// Replaces an account's groups with `groups`, skipping any that don't exist.
pub(super) fn put_in_groups(
    db: &Connection,
    account: AccountId,
    groups: &[GroupId],
) -> rusqlite::Result<()> {
    db.prepare("DELETE FROM group_members WHERE account_id = ?1")?
        .execute([account.get()])?;
    let mut add = db.prepare(
        "INSERT OR IGNORE INTO group_members (group_id, account_id)
         SELECT id, ?2 FROM groups WHERE id = ?1",
    )?;
    for group in groups {
        add.execute((group.get(), account.get()))?;
    }
    Ok(())
}

fn all_groups(db: &Connection) -> rusqlite::Result<Vec<GroupInfo>> {
    db.prepare(
        "SELECT g.id, g.name, (SELECT COUNT(*) FROM group_members m WHERE m.group_id = g.id)
         FROM groups g ORDER BY g.name_key, g.id",
    )?
    .query_map([], |row| {
        Ok(GroupInfo {
            id: GroupId::new(row.get(0)?),
            name: row.get(1)?,
            members: row.get::<_, i64>(2)?.try_into().unwrap_or(0),
        })
    })?
    .collect()
}

/// Accounts with their groups: all of them, or just `only`.
/// Whether `account` is ranked above `actor` (2026-11-15: nobody may
/// affect an account ranked above theirs). The Admin outranks everyone else,
/// so from the web nobody but the Admin can touch the Admin's account. A
/// missing account outranks nobody.
pub(super) fn outranks(
    db: &Connection,
    account: AccountId,
    actor: AccountId,
) -> rusqlite::Result<bool> {
    let rank = |id: AccountId| -> rusqlite::Result<Option<Rank>> {
        db.prepare("SELECT owner, role, rank FROM accounts WHERE id = ?1")?
            .query_row([id.get()], |row| {
                let (owner, role, rank): (bool, String, String) =
                    (row.get(0)?, row.get(1)?, row.get(2)?);
                Ok(Rank::from_columns(owner, &role, &rank))
            })
            .optional()
    };
    Ok(match (rank(account)?, rank(actor)?) {
        // Co-Admins don't act on each other: only THE Admin does
        // (2026-11-16, issue #14).
        (Some(Rank::CoAdmin), Some(mine)) => account != actor && mine != Rank::Admin,
        (Some(theirs), Some(mine)) => !mine.at_least(theirs),
        (Some(_), None) => true,
        (None, _) => false,
    })
}

/// Whether `actor` may act on `account` (nobody acts on a higher rank), for
/// changes made outside this module (step 37's app accounts).
pub fn may_act_on(db: &Connection, account: AccountId, actor: AccountId) -> rusqlite::Result<bool> {
    Ok(!outranks(db, account, actor)?)
}

/// Whether `actor` is at least `rank` (so may give it).
fn outranks_or_equal(db: &Connection, actor: AccountId, rank: Rank) -> rusqlite::Result<bool> {
    let mine = db
        .prepare("SELECT owner, role, rank FROM accounts WHERE id = ?1")?
        .query_row([actor.get()], |row| {
            let (owner, role, member): (bool, String, String) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            Ok(Rank::from_columns(owner, &role, &member))
        })
        .optional()?;
    Ok(mine.is_some_and(|mine| mine.at_least(rank)))
}

/// Deletes an account and everything that hangs on it: its logins and
/// sessions, two-factor, ways in, group places and wrong tries. The one place
/// an account is removed, for an admin's delete and for a person deleting
/// their own. The caller has already checked who may do it, and writes the
/// activity entry.
pub(super) fn remove_account(db: &Connection, account: AccountId) -> rusqlite::Result<()> {
    let name: Option<String> = db
        .prepare("SELECT username FROM accounts WHERE id = ?1")?
        .query_row([account.get()], |row| row.get(0))
        .optional()?;
    db.prepare("DELETE FROM accounts WHERE id = ?1")?
        .execute([account.get()])?;
    if let Some(name) = name {
        crate::events::record(
            db,
            crate::events::EventKind::MemberLeft,
            &name,
            jiff::Timestamp::now().as_second(),
        )?;
    }
    // The number can be given to a new account. Entries keep the name they
    // were written with (the log shows that), but not the number. Any new
    // table that stores an account number without a foreign key or a delete
    // trigger must be cleared here too.
    db.prepare("UPDATE activity SET actor_id = NULL WHERE actor_id = ?1")?
        .execute([account.get()])?;
    // Its wrong tries go too: the number can be given to the next new
    // account, which would otherwise start out locked.
    limits::clear(db, &limits::account_subject(account.get()))?;
    limits::clear(db, &limits::code_subject(account.get()))?;
    Ok(())
}

pub(super) fn name_and_owner(
    db: &Connection,
    account: AccountId,
) -> rusqlite::Result<Option<(String, bool)>> {
    db.prepare("SELECT username, owner FROM accounts WHERE id = ?1")?
        .query_row([account.get()], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()
}

fn listings(db: &Connection, only: Option<AccountId>) -> rusqlite::Result<Vec<AccountListing>> {
    let groups = all_groups(db)?;
    let sql = format!(
        "SELECT a.id, a.username, a.role,
                EXISTS (SELECT 1 FROM second_steps s
                        WHERE s.account_id = a.id AND s.confirmed_at IS NOT NULL),
                a.owner, a.must_change_password, a.rank, a.email, a.email_confirmed,
                {}, a.access_until, a.locked_at, a.locked_reason, a.created_at
         FROM accounts a
         WHERE ?1 IS NULL OR a.id = ?1
         ORDER BY a.username_key",
        super::external::service_sql("a")
    );
    let mut statement = db.prepare(&sql)?;
    let mut member_of = db.prepare("SELECT group_id FROM group_members WHERE account_id = ?1")?;
    let rows = statement
        .query_map([only.map(AccountId::get)], |row| {
            let role: String = row.get(2)?;
            let has_second_step: bool = row.get(3)?;
            Ok((
                AccountId::new(row.get(0)?),
                row.get::<_, String>(1)?,
                if role == role_text(Role::Admin) {
                    Role::Admin
                } else {
                    Role::Member
                },
                if has_second_step {
                    SecondStep::SetUp
                } else {
                    SecondStep::NotSetUp
                },
                row.get::<_, bool>(4)?,
                row.get::<_, bool>(5)?,
                Rank::from_columns(row.get(4)?, &role, &row.get::<_, String>(6)?),
                {
                    let address: Option<String> = row.get(7)?;
                    let confirmed: bool = row.get(8)?;
                    address.map(|address| EmailOnFile { address, confirmed })
                },
                super::external::service_from_sql(row.get(9)?),
                row.get::<_, Option<i64>>(10)?,
                {
                    let at: Option<i64> = row.get(11)?;
                    let reason: Option<String> = row.get(12)?;
                    at.map(|at| {
                        (
                            at,
                            reason
                                .as_deref()
                                .and_then(super::LockReason::from_key)
                                .unwrap_or(super::LockReason::ByAdmin),
                        )
                    })
                },
                row.get::<_, i64>(13)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut out = Vec::with_capacity(rows.len());
    for (
        id,
        username,
        role,
        second_step,
        owner,
        must_change_password,
        rank,
        email,
        external,
        access_until,
        locked,
        created_at,
    ) in rows
    {
        let ids = member_of
            .query_map([id.get()], |row| row.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        out.push(AccountListing {
            id,
            username,
            role,
            rank,
            second_step,
            groups: groups
                .iter()
                .filter(|group| ids.contains(&group.id.get()))
                .cloned()
                .collect(),
            owner,
            must_change_password,
            email,
            external,
            access_until,
            locked,
            created_at,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_names_are_trimmed_and_checked() {
        assert_eq!(check_group_name("  Family "), Ok("Family"));
        assert_eq!(check_group_name("   "), Err(GroupNameRefused::Empty));
        assert_eq!(
            check_group_name(&"g".repeat(MAX_GROUP_NAME_CHARS + 1)),
            Err(GroupNameRefused::TooLong)
        );
        assert_eq!(
            check_group_name("Band\nmembers"),
            Err(GroupNameRefused::BadCharacters)
        );
        // Spaces inside a name are fine, unlike usernames.
        assert_eq!(check_group_name("Band members"), Ok("Band members"));
    }
}
