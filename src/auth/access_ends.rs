//! Time-limited access (#315): an invite can give an account N days, then it
//! is locked. A lock can be undone; nothing here ever deletes an account.
//!
//! # The one rule
//!
//! An account's access has **ended** when it is a member and either it is
//! locked (`locked_at` set) or its end has passed (`access_until` set and
//! `<=` now). Admins (the Admin and Co-Admins) never expire: the rule ignores
//! the columns for an admin, and the database refuses to hold them for one
//! (migration 0095).
//!
//! Only this file spells the rule out ([`ended_sql`], [`access_ended`]). It
//! is checked when someone tries to get in ([`check`], whose proof
//! [`AccessOpen`] `store_session` demands) and on every request
//! (`session_if_nothing_to_write`, `live_session`), so access ends at the
//! second it should. The job ([`Auth::keep_watching`]) only tidies up.

use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};

use super::AccountId;
use super::activity::{self, Event, Record};
use super::email::cancel_links;
use super::service::{Auth, AuthError, end_all_sessions};
use super::settings::read_site_settings;
use crate::events::EventKind;
use crate::mail::{Mail, Message};
use crate::web::clock::Moment;
use crate::web::text::{Language, Text};

pub(super) const DAY_SECONDS: i64 = 24 * 60 * 60;
/// The "ending soon" email goes this long before the end.
const WARN_SECONDS: i64 = 3 * DAY_SECONDS;
/// The longest access an admin may give or an invite may carry, in days.
pub const ACCESS_DAYS_MAX: u16 = 3650;
/// The job waits this long after start, then runs this often. Being late
/// never lets anyone in: the rule is checked on every sign-in and request.
const FIRST_RUN: Duration = Duration::from_secs(60);
const EVERY: Duration = Duration::from_secs(10 * 60);

/// Why an account is locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockReason {
    /// Its time ran out.
    Ended,
    /// An admin locked it.
    ByAdmin,
}

impl LockReason {
    pub(super) fn from_key(key: &str) -> Option<Self> {
        match key {
            "ended" => Some(Self::Ended),
            "by_admin" => Some(Self::ByAdmin),
            _ => None,
        }
    }
}

/// The rule as an SQL condition on the `accounts` row called `alias`, for
/// queries that join it. `now` is a number, never typed text.
pub(super) fn ended_sql(alias: &str, now: i64) -> String {
    format!(
        "({alias}.role = 'member' AND ({alias}.locked_at IS NOT NULL \
         OR ({alias}.access_until IS NOT NULL AND {alias}.access_until <= {now})))"
    )
}

/// Whether this account's access has ended. An account that doesn't exist
/// counts as ended: nothing opens for it.
pub fn access_ended(db: &Connection, account: AccountId, now: i64) -> rusqlite::Result<bool> {
    let sql = format!(
        "SELECT {} FROM accounts a WHERE a.id = ?1",
        ended_sql("a", now)
    );
    Ok(db
        .prepare(&sql)?
        .query_row([account.get()], |row| row.get(0))
        .optional()?
        .unwrap_or(true))
}

/// Proof that an account's access was open when it was checked, in the
/// transaction that goes on to use it. Only [`check`] makes one; `store_session`
/// takes one, so no sign-in can finish without the check.
#[derive(Debug)]
pub(in crate::auth) struct AccessOpen {
    account: AccountId,
}

impl AccessOpen {
    pub(in crate::auth) fn account(&self) -> AccountId {
        self.account
    }
}

/// Reads the account again by its number (never a copy made earlier) and
/// gives the proof if its access is open, `None` if it has ended.
pub(in crate::auth) fn check(
    db: &Connection,
    account: AccountId,
    now: i64,
) -> rusqlite::Result<Option<AccessOpen>> {
    Ok((!access_ended(db, account, now)?).then_some(AccessOpen { account }))
}

/// Writes the entry for a person turned away after proving who they are.
pub(in crate::auth) fn log_refused(
    db: &Connection,
    account: AccountId,
    from: std::net::IpAddr,
    now: i64,
) -> rusqlite::Result<()> {
    activity::record(
        db,
        now,
        Record::new(Event::SignInRefusedAccessEnded, Some(account), Some(from)),
    )
}

/// What `access_warned_at` should be for an end: set to now when the end is
/// within the warning time (so no email goes the moment access is given),
/// empty otherwise.
fn warned_for(until: Option<i64>, now: i64) -> Option<i64> {
    until
        .filter(|until| until - now <= WARN_SECONDS)
        .map(|_| now)
}

/// Locks a member. For [`LockReason::Ended`] only when its end has really
/// passed (the filter is in the statement itself, not trusted from the
/// caller). Never an admin. Ends every session, half-finished sign-in and
/// waiting email link. Passkeys stay: sign-in answers a decoy when there are
/// none, so deleting them would show the lock. Returns whether it locked.
pub(in crate::auth) fn lock(
    db: &Connection,
    account: AccountId,
    reason: LockReason,
    now: i64,
) -> rusqlite::Result<bool> {
    let sql = match reason {
        LockReason::Ended => {
            "UPDATE accounts SET locked_at = ?1, locked_reason = 'ended'
             WHERE id = ?2 AND role = 'member' AND locked_at IS NULL
               AND access_until IS NOT NULL AND access_until <= ?1"
        }
        LockReason::ByAdmin => {
            "UPDATE accounts SET locked_at = ?1, locked_reason = 'by_admin'
             WHERE id = ?2 AND role = 'member' AND locked_at IS NULL"
        }
    };
    if db.prepare(sql)?.execute((now, account.get()))? == 0 {
        return Ok(false);
    }
    end_all_sessions(db, account.get())?;
    db.prepare("DELETE FROM pending_logins WHERE account_id = ?1")?
        .execute([account.get()])?;
    cancel_links(db, account, now)?;
    Ok(true)
}

/// Unlocks a member an admin locked, if their end is ahead or absent. The
/// warning starts over. Returns whether it unlocked.
pub(in crate::auth) fn unlock_by_admin(
    db: &Connection,
    account: AccountId,
    now: i64,
) -> rusqlite::Result<bool> {
    Ok(db
        .prepare(
            "UPDATE accounts SET locked_at = NULL, locked_reason = NULL,
                 access_warned_at = CASE WHEN access_until IS NOT NULL
                     AND access_until - ?1 <= ?3 THEN ?1 ELSE NULL END
             WHERE id = ?2 AND role = 'member' AND locked_reason = 'by_admin'
               AND (access_until IS NULL OR access_until > ?1)",
        )?
        .execute((now, account.get(), WARN_SECONDS))?
        > 0)
}

/// Sets a member's end (or removes it with `None`), starts the warning over
/// and lifts a lock the end caused (an admin's own lock stays). Never an
/// admin.
pub(in crate::auth) fn put_end(
    db: &Connection,
    account: AccountId,
    until: Option<i64>,
    now: i64,
) -> rusqlite::Result<()> {
    db.prepare(
        "UPDATE accounts SET access_until = ?1, access_warned_at = ?2,
             locked_at = CASE WHEN locked_reason = 'ended' THEN NULL ELSE locked_at END,
             locked_reason = CASE WHEN locked_reason = 'ended' THEN NULL ELSE locked_reason END
         WHERE id = ?3 AND role = 'member'",
    )?
    .execute((until, warned_for(until, now), account.get()))?;
    Ok(())
}

/// The end a new account gets from an invite that gives `days`.
pub(in crate::auth) fn end_for_days(days: Option<u16>, now: i64) -> Option<i64> {
    days.map(|days| now + i64::from(days) * DAY_SECONDS)
}

/// A member's end and lock, as stored.
pub(super) type AccessState = (Option<i64>, Option<(i64, LockReason)>);

/// What a member's end and lock are, as stored.
pub(super) fn state_of(
    db: &Connection,
    account: AccountId,
) -> rusqlite::Result<Option<AccessState>> {
    db.prepare("SELECT access_until, locked_at, locked_reason FROM accounts WHERE id = ?1")?
        .query_row([account.get()], |row| {
            let locked: Option<i64> = row.get(1)?;
            let reason: Option<String> = row.get(2)?;
            Ok((
                row.get(0)?,
                locked.map(|at| {
                    (
                        at,
                        reason
                            .as_deref()
                            .and_then(LockReason::from_key)
                            .unwrap_or(LockReason::ByAdmin),
                    )
                }),
            ))
        })
        .optional()
}

/// Words for the log: when an end is, or that there is none.
pub(super) fn end_words(until: Option<i64>) -> String {
    match until {
        Some(until) => format!("ends {}", Moment::from_epoch(until).shown),
        None => "no end".to_string(),
    }
}

/// What one run of the job found to tell.
struct Warning {
    to: String,
    until: i64,
}

struct Tidied {
    warnings: Vec<Warning>,
    site_name: String,
    zone: String,
}

impl Auth {
    /// One run of the job: locks members whose time is up (once each), logs
    /// it, tells admins, and picks who gets the "ending soon" email, marking
    /// them in the same transaction so it never goes twice. Admins and ends
    /// still ahead are left alone.
    async fn tidy_access(&self, now: i64, can_send: bool) -> Result<Tidied, AuthError> {
        self.run(move |db, _| {
            let due: Vec<(i64, String)> = db
                .prepare(
                    "SELECT id, username FROM accounts
                     WHERE role = 'member' AND locked_at IS NULL
                       AND access_until IS NOT NULL AND access_until <= ?1
                     ORDER BY id",
                )?
                .query_map([now], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (id, username) in due {
                if !lock(db, AccountId::new(id), LockReason::Ended, now)? {
                    continue;
                }
                activity::record(
                    db,
                    now,
                    Record::new(Event::AccessEnded, None, None).subject(&username),
                )?;
                crate::events::record(db, EventKind::MemberExpired, &username, now)?;
            }

            // The warning pass always runs: every member with an end soon
            // gets one notification, mail or not. The email is queued only
            // when mail is set up and the address is confirmed, in the same
            // transaction that marks the warning sent, so it is one
            // notification and at most one email.
            let settings = read_site_settings(db, crate::hub_site::HubSiteId::MAIN)?;
            let zone =
                super::settings::time_zone(&settings.time_zone).unwrap_or(jiff::tz::TimeZone::UTC);
            let soon: Vec<(i64, Option<String>, i64)> = db
                .prepare(
                    "SELECT id, CASE WHEN email_confirmed = 1 THEN email END, access_until
                     FROM accounts
                     WHERE role = 'member' AND locked_at IS NULL
                       AND access_until IS NOT NULL AND access_until > ?1
                       AND access_until - ?1 <= ?2
                       AND access_warned_at IS NULL
                     ORDER BY id",
                )?
                .query_map((now, WARN_SECONDS), |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut warnings = Vec::new();
            for (id, email, until) in soon {
                let date = crate::web::clock::day(until, &zone);
                let language = Language::default();
                let title = Text::AccessEndingNoticeTitle.say(language);
                let body = Text::AccessEndingMailBody
                    .say(language)
                    .replace("{site}", &settings.site_name)
                    .replace("{date}", &date);
                db.prepare("UPDATE accounts SET access_warned_at = ?1 WHERE id = ?2")?
                    .execute((now, id))?;
                crate::notifications::note_access_ends(db, id, &title, &body, now)?;
                if let (true, Some(to)) = (can_send, email) {
                    warnings.push(Warning { to, until });
                }
            }
            Ok(Tidied {
                warnings,
                site_name: settings.site_name,
                zone: settings.time_zone,
            })
        })
        .await
    }

    /// Runs the job once (the loop calls this; tests call it too), sending
    /// the warnings if mail is set up. A failed send is logged, not retried.
    pub async fn watch_access_once(&self, mail: &Mail, now: i64) -> Result<(), AuthError> {
        // The notification is written either way; the email only when mail
        // is set up (and the address confirmed).
        let can_send = mail.is_set_up().await.unwrap_or(false);
        let tidied = self.tidy_access(now, can_send).await?;
        let zone = super::settings::time_zone(&tidied.zone).unwrap_or(jiff::tz::TimeZone::UTC);
        let messages: Vec<Message> = tidied
            .warnings
            .iter()
            .filter_map(|warning| {
                let date = crate::web::clock::day(warning.until, &zone);
                let language = Language::default();
                let subject = Text::AccessEndingMailSubject
                    .say(language)
                    .replace("{site}", &tidied.site_name);
                let body = Text::AccessEndingMailBody
                    .say(language)
                    .replace("{site}", &tidied.site_name)
                    .replace("{date}", &date);
                Message::new(&warning.to, &subject, &body).ok()
            })
            .collect();
        if let Err(error) = mail.send_all(messages, now).await {
            crate::mail::log_failure(&error);
        }
        Ok(())
    }
}

/// Watches for accounts whose time is up, for as long as Bottleship runs.
pub async fn keep_watching(auth: Auth, mail: Mail) {
    tokio::time::sleep(FIRST_RUN).await;
    loop {
        let now = jiff::Timestamp::now().as_second();
        if let Err(error) = auth.watch_access_once(&mail, now).await {
            eprintln!("Bottleship: the access check failed: {error}");
        }
        tokio::time::sleep(EVERY).await;
    }
}

/// What an admin may do to a member's access (#315).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessAction {
    /// Add days to the end (counted from the later of now and the old end);
    /// lifts a lock the end caused.
    GiveTime(u16),
    /// Remove the end; lifts a lock the end caused.
    NoEnd,
    /// Unlock an account an admin locked, while its end is ahead or absent.
    Unlock,
    /// Lock now and sign them out everywhere.
    LockNow,
}

/// Who may act: the rank rule (nobody on themselves or a higher rank, and a
/// Co-Admin never on another Co-Admin or the Admin) and only on members.
/// Gives the person's name, or why not.
fn may_change_access(
    db: &Connection,
    actor: AccountId,
    account: AccountId,
) -> rusqlite::Result<Result<String, super::AccountChange>> {
    use super::AccountChange;
    let found: Option<(String, String)> = db
        .prepare("SELECT username, role FROM accounts WHERE id = ?1")?
        .query_row([account.get()], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    let Some((username, role)) = found else {
        return Ok(Err(AccountChange::Gone));
    };
    if account == actor {
        return Ok(Err(AccountChange::IsYou));
    }
    if super::directory::outranks(db, account, actor)? {
        return Ok(Err(AccountChange::Outranked));
    }
    if role != super::service::role_text(super::Role::Member) {
        return Ok(Err(AccountChange::IsAdmin));
    }
    Ok(Ok(username))
}

impl Auth {
    /// Whether this admin may act on one member's app accounts (a new
    /// password in one, or removing one): the same rank rule as access.
    /// Gives the member's name, or why not.
    pub async fn app_accounts_of(
        &self,
        who: &super::AdminSession,
        account: AccountId,
    ) -> Result<Result<String, super::AccountChange>, AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| Ok(may_change_access(db, actor, account)?))
            .await
    }

    /// Changes a member's access: more time, no end, unlock, or lock now.
    /// Each is one entry in the activity log, under the admin's name.
    pub async fn change_access(
        &self,
        who: &super::AdminSession,
        account: AccountId,
        action: AccessAction,
        from: std::net::IpAddr,
        now: i64,
    ) -> Result<super::AccountChange, AuthError> {
        use super::AccountChange;
        let actor = who.account_id();
        self.run(move |db, _| {
            let username = match may_change_access(db, actor, account)? {
                Ok(username) => username,
                Err(refused) => return Ok(refused),
            };
            let Some((until, _)) = state_of(db, account)? else {
                return Ok(AccountChange::Gone);
            };
            match action {
                AccessAction::GiveTime(days) => {
                    if !(1..=ACCESS_DAYS_MAX).contains(&days) {
                        return Ok(AccountChange::BadDays);
                    }
                    let start = until.map_or(now, |until| until.max(now));
                    let after = start + i64::from(days) * DAY_SECONDS;
                    put_end(db, account, Some(after), now)?;
                    activity::record(
                        db,
                        now,
                        Record::new(Event::AccessChanged, Some(actor), Some(from))
                            .subject(&username)
                            .change(&end_words(until), &end_words(Some(after))),
                    )?;
                }
                AccessAction::NoEnd => {
                    put_end(db, account, None, now)?;
                    activity::record(
                        db,
                        now,
                        Record::new(Event::AccessChanged, Some(actor), Some(from))
                            .subject(&username)
                            .change(&end_words(until), &end_words(None)),
                    )?;
                }
                AccessAction::Unlock => {
                    if !unlock_by_admin(db, account, now)? {
                        return Ok(AccountChange::CantUnlock);
                    }
                    activity::record(
                        db,
                        now,
                        Record::new(Event::AccountUnlocked, Some(actor), Some(from))
                            .subject(&username),
                    )?;
                }
                AccessAction::LockNow => {
                    // Already locked: nothing to do, nothing to log.
                    if lock(db, account, LockReason::ByAdmin, now)? {
                        activity::record(
                            db,
                            now,
                            Record::new(Event::AccountLocked, Some(actor), Some(from))
                                .subject(&username),
                        )?;
                    }
                }
            }
            Ok(AccountChange::Done)
        })
        .await
    }

    /// A member's own end, for their account page: `None` when there is none
    /// (or they are an admin, who never have one).
    pub async fn own_access_end(
        &self,
        who: &super::UserSession,
        now: i64,
    ) -> Result<Option<i64>, AuthError> {
        let account = who.account_id();
        self.read(move |db, _| {
            Ok(state_of(db, account)?
                .and_then(|(until, _)| until)
                .filter(|until| *until > now))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn database() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    /// Adds an account; `until` and `locked` are written as given (members only).
    fn add(
        db: &Connection,
        name: &str,
        role: &str,
        until: Option<i64>,
        locked: Option<i64>,
    ) -> AccountId {
        db.execute(
            "INSERT INTO accounts (username, username_key, password_hash, role, created_at,
                                   access_until, locked_at, locked_reason)
             VALUES (?1, ?1, 'x', ?2, 0, ?3, ?4, CASE WHEN ?4 IS NULL THEN NULL ELSE 'by_admin' END)",
            (name, role, until, locked),
        )
        .unwrap();
        AccountId::new(db.last_insert_rowid())
    }

    #[test]
    fn the_rule_ends_a_member_at_the_end_second_or_when_locked() {
        let db = database();
        let past = add(&db, "past", "member", Some(100), None);
        let exactly = add(&db, "exactly", "member", Some(200), None);
        let ahead = add(&db, "ahead", "member", Some(201), None);
        let forever = add(&db, "forever", "member", None, None);
        let locked = add(&db, "locked", "member", None, Some(5));
        assert!(access_ended(&db, past, 200).unwrap());
        assert!(access_ended(&db, exactly, 200).unwrap());
        assert!(!access_ended(&db, ahead, 200).unwrap());
        assert!(!access_ended(&db, forever, 1_000_000).unwrap());
        assert!(access_ended(&db, locked, 1).unwrap());
        // An account that is not there opens nothing.
        assert!(access_ended(&db, AccountId::new(9999), 1).unwrap());
    }

    #[test]
    fn an_admin_with_stray_columns_is_never_ended() {
        let db = database();
        let admin = add(&db, "boss", "admin", None, None);
        // The database's guard refuses stray columns, so drop it to prove the
        // rule itself ignores them.
        db.execute_batch(
            "DROP TRIGGER accounts_admin_no_end_update;
             UPDATE accounts SET access_until = 1, locked_at = 1, locked_reason = 'ended';",
        )
        .unwrap();
        assert!(!access_ended(&db, admin, 1_000).unwrap());
        assert!(check(&db, admin, 1_000).unwrap().is_some());
    }

    #[test]
    fn the_proof_carries_the_account_it_was_made_for() {
        let db = database();
        let open = add(&db, "open", "member", None, None);
        let gone = add(&db, "gone", "member", Some(1), None);
        assert_eq!(check(&db, open, 10).unwrap().unwrap().account(), open);
        assert!(check(&db, gone, 10).unwrap().is_none());
    }

    #[test]
    fn lock_sets_both_columns_and_clears_sessions_logins_and_links() {
        let db = database();
        let id = add(&db, "robin", "member", Some(50), None);
        db.execute_batch(
            "INSERT INTO sessions (token_hash, account_id, passed_second_step, created_at, last_seen_at, expires_at)
                 VALUES (x'01', 1, 0, 0, 0, 99), (x'02', 1, 0, 0, 0, 99);",
        )
        .unwrap();
        db.execute(
            "INSERT INTO pending_logins (token_hash, account_id, needs, expires_at) VALUES (x'03', 1, 'code', 99)",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO email_links (code_hash, account_id, purpose, address, password_hash, made_at, expires_at)
             VALUES (x'04', 1, 'reset', 'a@b.c', 'x', 0, 99)",
            [],
        )
        .unwrap();
        // Not yet ended: the job's lock refuses.
        assert!(!lock(&db, id, LockReason::Ended, 49).unwrap());
        assert!(lock(&db, id, LockReason::Ended, 50).unwrap());
        let (at, reason): (i64, String) = db
            .query_row(
                "SELECT locked_at, locked_reason FROM accounts WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((at, reason.as_str()), (50, "ended"));
        let left = |sql: &str| -> i64 { db.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(left("SELECT COUNT(*) FROM sessions"), 0);
        assert_eq!(left("SELECT COUNT(*) FROM pending_logins"), 0);
        assert_eq!(
            left("SELECT COUNT(*) FROM email_links WHERE used_at IS NULL"),
            0
        );
        // Locking twice does nothing the second time.
        assert!(!lock(&db, id, LockReason::Ended, 60).unwrap());
        assert!(!lock(&db, id, LockReason::ByAdmin, 60).unwrap());
    }

    #[test]
    fn lock_refuses_an_admin() {
        let db = database();
        let admin = add(&db, "boss", "admin", None, None);
        assert!(!lock(&db, admin, LockReason::ByAdmin, 5).unwrap());
        assert!(!lock(&db, admin, LockReason::Ended, 5).unwrap());
    }

    #[test]
    fn passkeys_are_not_deleted_by_a_lock() {
        let db = database();
        let id = add(&db, "robin", "member", None, None);
        db.execute(
            "INSERT INTO passkeys (account_id, name, credential_id, credential, domain, user_handle, added_at)
             VALUES (1, 'phone', 'abc', '{}', 'example.com', '12345678-1234-1234-1234-123456789012', 0)",
            [],
        )
        .unwrap();
        assert!(lock(&db, id, LockReason::ByAdmin, 5).unwrap());
        let kept: i64 = db
            .query_row("SELECT COUNT(*) FROM passkeys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, 1);
    }

    #[test]
    fn no_end_and_unlock_clear_both_columns_and_restart_the_warning() {
        let db = database();
        let id = add(&db, "robin", "member", Some(10), None);
        assert!(lock(&db, id, LockReason::Ended, 10).unwrap());
        // Unlock is only for an admin's lock.
        assert!(!unlock_by_admin(&db, id, 20).unwrap());
        put_end(&db, id, None, 20).unwrap();
        let (until, locked, reason, warned): (
            Option<i64>,
            Option<i64>,
            Option<String>,
            Option<i64>,
        ) = db
            .query_row(
                "SELECT access_until, locked_at, locked_reason, access_warned_at FROM accounts",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!((until, locked, reason, warned), (None, None, None, None));

        // An admin's lock: unlock works while the end is ahead or absent.
        assert!(lock(&db, id, LockReason::ByAdmin, 30).unwrap());
        assert!(unlock_by_admin(&db, id, 40).unwrap());
        assert!(!access_ended(&db, id, 41).unwrap());
        // A new end within three days is marked as warned (no email at once).
        put_end(&db, id, Some(100 + DAY_SECONDS), 100).unwrap();
        let warned: Option<i64> = db
            .query_row("SELECT access_warned_at FROM accounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(warned, Some(100));
        put_end(&db, id, Some(100 + 10 * DAY_SECONDS), 100).unwrap();
        let warned: Option<i64> = db
            .query_row("SELECT access_warned_at FROM accounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(warned, None);
    }

    #[test]
    fn put_end_never_touches_an_admin() {
        let db = database();
        let admin = add(&db, "boss", "admin", None, None);
        put_end(&db, admin, Some(5), 1).unwrap();
        let until: Option<i64> = db
            .query_row(
                "SELECT access_until FROM accounts WHERE id = ?1",
                [admin.get()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(until, None);
    }
}
