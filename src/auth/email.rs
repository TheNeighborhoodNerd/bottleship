//! Email addresses on accounts (roadmap step 16), and the one-time links
//! sent to them.
//!
//! An address is **optional** everywhere (2026-11-15: "No user should
//! ever HAVE to use a email"). A person sets their own on the account page
//! (with their password, E5); an admin can set one on the Users page, but
//! not for an account ranked above theirs. Either way the address must be
//! **confirmed** by a link sent to it before any password-reset link goes
//! there (E1): a typo must never send a takeover link to a stranger.
//!
//! Links are stored as fingerprints only, like sign-in tokens and invite
//! links. Changing or removing an address cancels every link waiting for
//! the account.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use super::access_ends;
use super::activity::{self, Event, Record};
use super::directory::{EmailOnFile, outranks};
use super::limits::{self, account_subject};
use super::password;
use super::password::PasswordRefused;
use super::service::{
    Auth, AuthError, account_by_key, account_row_by_id, address_wait, charge_failures,
    end_all_sessions, refund_failures, username_key,
};
use super::{AccountId, AdminSession, UserSession, secrets};

/// How long a confirm link works.
pub const CONFIRM_LINK_SECONDS: i64 = 24 * 60 * 60;
/// How long a reset link works (E2).
pub const RESET_LINK_SECONDS: i64 = 60 * 60;
/// At most this many reset links an hour for one account (E4).
const RESETS_PER_HOUR: i64 = 3;
/// At most one "tell an admin" alert an hour for one account (E4).
const ALERT_EVERY_SECONDS: i64 = 60 * 60;
/// Alerts nobody dismissed go away after a week (E3).
const ALERT_KEPT_SECONDS: i64 = 7 * 24 * 60 * 60;
/// At most this many alerts an hour, over all accounts, are emailed to the
/// admins; the rest still show on the admin pages (no mail flood).
const ALERT_EMAILS_PER_HOUR: i64 = 10;

/// What asking for a reset link came to. The page says the same words for
/// `Send` and `Nothing` (E3), so it never tells whether an address is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResetAsked {
    /// Email `code`'s link to `to`.
    Send {
        to: String,
        code: String,
    },
    Nothing,
    TooManyTries {
        wait_seconds: i64,
    },
}

/// What using a reset link came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkReset {
    Done,
    /// Wrong, used, newer one asked for, run out, or the password or address
    /// changed since: one answer for all.
    NotValid,
    Refused(PasswordRefused),
    TooManyTries {
        wait_seconds: i64,
    },
}

/// What "I have no email address: tell an admin" came to. The page says the
/// same words for `Raised` and `Nothing`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlertAsked {
    /// `admins_to_email`: admins with a confirmed address, to tell by email
    /// too. `for_owner`: the alert is about the Admin, whom only
    /// `bottleship reset-password` can help.
    Raised {
        admins_to_email: Vec<String>,
        for_owner: bool,
        /// The name as the account has it (not as typed).
        username: String,
    },
    Nothing,
    TooManyTries {
        wait_seconds: i64,
    },
}

/// A waiting alert, for the admin pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminAlert {
    pub id: i64,
    /// Whose password it is about.
    pub account: AccountId,
    pub username: String,
    pub raised_at: i64,
    /// The address the request came from.
    pub address: Option<String>,
    /// About the Admin: only `bottleship reset-password` on the server helps.
    pub for_owner: bool,
}

/// What setting or removing an address came to.
///
/// There is no "another account has it" answer: that would tell anyone
/// signed in whose address is on file (review of step 16). An address
/// another account has confirmed is saved like any other and sent a link;
/// only the person who reads that mailbox learns, on opening the link, that
/// the address is already used ([`EmailConfirmed::UsedElsewhere`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmailChange {
    /// Saved, waiting to be confirmed. `confirm_code` goes in the link the
    /// caller emails to `address`; it is never stored.
    Saved {
        address: String,
        confirm_code: String,
    },
    Removed,
    /// The same confirmed address was saved again: nothing changed (it
    /// stays confirmed, and waiting reset links still work).
    Unchanged,
    NotAnAddress,
    /// The account was deleted meanwhile.
    Gone,
}

/// Why a person's change to their own address was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnEmailRefused {
    WrongPassword,
    TooManyTries { wait_seconds: i64 },
}

/// Why an admin's change to someone's address was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailForRefused {
    /// The account is ranked above the admin's.
    IsHigherRank,
    /// An admin's own address is changed on the account page, with their
    /// password (E5), not on the Users page.
    IsYou,
}

/// What opening a confirm link came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailConfirmed {
    Yes,
    /// Wrong, used, run out, or the account's address changed since.
    NotValid,
    /// Another account confirmed this address first. Said only to whoever
    /// opened the link, who reads that mailbox.
    UsedElsewhere,
}

impl Auth {
    /// The person's own address, if they have one.
    pub async fn own_email(&self, who: &UserSession) -> Result<Option<EmailOnFile>, AuthError> {
        let id = who.account_id();
        self.read(move |db, _| Ok(email_of(db, id)?)).await
    }

    /// Sets (`Some`) or removes (`None`) the person's own address. Needs
    /// their current password (E5), counted like a sign-in try.
    pub async fn set_own_email(
        &self,
        who: &UserSession,
        current_password: &str,
        address: Option<&str>,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<EmailChange, OwnEmailRefused>, AuthError> {
        let id = who.account_id();
        let address = match typed_address(address) {
            Ok(address) => address,
            Err(change) => return Ok(Ok(change)),
        };
        let before = self
            .run(move |db, _| {
                let Some(row) = account_row_by_id(db, id)? else {
                    return Ok(Err(Ok(EmailChange::Gone)));
                };
                if let Some(wait_seconds) = address_wait(db, from, now)? {
                    return Ok(Err(Err(OwnEmailRefused::TooManyTries { wait_seconds })));
                }
                Ok(Ok((row.password_hash, charge_failures(db, id, from, now)?)))
            })
            .await?;
        let (stored, charged) = match before {
            Err(outcome) => return Ok(outcome),
            Ok(found) => found,
        };
        let typed = current_password.to_string();
        let matches = self
            .hash_work(move || password::password_matches(&stored, &typed))
            .await?;
        if !matches {
            return Ok(Err(OwnEmailRefused::WrongPassword));
        }
        self.run(move |db, _| {
            refund_failures(db, charged)?;
            put_address(db, id, address.as_deref(), Some(id), Some(from), now)
        })
        .await
        .map(Ok)
    }

    /// An admin sets or removes someone's address, except for an account
    /// ranked above theirs. It still waits for its link (E1).
    pub async fn set_email_for(
        &self,
        who: &AdminSession,
        account: AccountId,
        address: Option<&str>,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<EmailChange, EmailForRefused>, AuthError> {
        let actor = who.account_id();
        if account == actor {
            return Ok(Err(EmailForRefused::IsYou));
        }
        let address = match typed_address(address) {
            Ok(address) => address,
            Err(change) => return Ok(Ok(change)),
        };
        self.run(move |db, _| {
            if account_row_by_id(db, account)?.is_none() {
                return Ok(Ok(EmailChange::Gone));
            }
            if outranks(db, account, actor)? {
                return Ok(Err(EmailForRefused::IsHigherRank));
            }
            put_address(
                db,
                account,
                address.as_deref(),
                Some(actor),
                Some(from),
                now,
            )
            .map(Ok)
        })
        .await
    }

    /// Opens a confirm link. It confirms only the address it was sent to
    /// (still the account's address, within a day, first use).
    pub async fn confirm_email(&self, code: &str, now: i64) -> Result<EmailConfirmed, AuthError> {
        let fingerprint = secrets::fingerprint(code);
        self.run(move |db, _| {
            let found: Option<(i64, i64, String)> = db
                .prepare(
                    "SELECT id, account_id, address FROM email_links
                     WHERE code_hash = ?1 AND purpose = 'confirm'
                       AND used_at IS NULL AND expires_at > ?2",
                )?
                .query_row((&fingerprint, now), |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .optional()?;
            let Some((link, account, address)) = found else {
                return Ok(EmailConfirmed::NotValid);
            };
            let key = address_key(&address);
            // Another account confirmed this address first: it stays theirs.
            let owned_elsewhere: bool = db
                .prepare(
                    "SELECT EXISTS (SELECT 1 FROM accounts
                     WHERE email_key = ?1 AND id != ?2 AND email_confirmed = 1)",
                )?
                .query_row((&key, account), |row| row.get(0))?;
            db.prepare("UPDATE email_links SET used_at = ?1 WHERE id = ?2")?
                .execute((now, link))?;
            if owned_elsewhere {
                return Ok(EmailConfirmed::UsedElsewhere);
            }
            // Only the very address the link went to (a change since, even
            // of capital letters, cancelled the link already).
            let confirmed = db
                .prepare(
                    "UPDATE accounts SET email_confirmed = 1
                     WHERE id = ?1 AND email IS NOT NULL AND email = ?2",
                )?
                .execute((account, &address))?;
            if confirmed == 0 {
                return Ok(EmailConfirmed::NotValid);
            }
            // The real owner has confirmed it: anyone else who typed it
            // (and never confirmed) loses it, and their links stop.
            let squatters: Vec<i64> = db
                .prepare(
                    "SELECT id FROM accounts
                     WHERE email_key = ?1 AND id != ?2 AND email_confirmed = 0",
                )?
                .query_map((&key, account), |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for other in squatters {
                db.prepare("UPDATE accounts SET email = NULL, email_key = NULL WHERE id = ?1")?
                    .execute([other])?;
                cancel_links(db, AccountId::new(other), now)?;
            }
            activity::record(
                db,
                now,
                Record::new(Event::EmailConfirmed, Some(AccountId::new(account)), None),
            )?;
            Ok(EmailConfirmed::Yes)
        })
        .await
    }
}

impl Auth {
    /// "Forgot your password?" with an email address (E3). Every request
    /// counts against the visitor's address (E4), apart from wrong
    /// passwords ([`limits::forgot_wait`]: per address, and per account from that address, #415); only an account's
    /// confirmed address gets a link, at most 3 an hour. A new link cancels
    /// the older ones. The caller emails the link (and says the same words
    /// whatever this returns).
    pub async fn ask_for_reset(
        &self,
        address: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<ResetAsked, AuthError> {
        let typed = address.trim().to_string();
        self.run(move |db, _| {
            let asked_for = address_key(&typed);
            if let Some(wait_seconds) = limits::forgot_wait(db, Some(&asked_for), from, now)? {
                return Ok(ResetAsked::TooManyTries { wait_seconds });
            }
            limits::record_forgot(db, Some(&asked_for), from, now)?;
            if crate::mail::parse_address(&typed).is_none() {
                return Ok(ResetAsked::Nothing);
            }
            // An account whose access has ended gets nothing, in the same
            // words as an address nobody has (#315).
            let found: Option<(i64, String, String)> = db
                .prepare(&format!(
                    "SELECT a.id, a.email, a.password_hash FROM accounts a
                     WHERE a.email_key = ?1 AND a.email_confirmed = 1
                       AND a.password_hash NOT LIKE '!from-%' AND NOT {}",
                    access_ends::ended_sql("a", now)
                ))?
                .query_row([address_key(&typed)], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .optional()?;
            let Some((account, to, password_hash)) = found else {
                return Ok(ResetAsked::Nothing);
            };
            let recent: i64 = db
                .prepare(
                    "SELECT COUNT(*) FROM email_links
                     WHERE account_id = ?1 AND purpose = 'reset' AND made_at > ?2",
                )?
                .query_row((account, now - 60 * 60), |row| row.get(0))?;
            if recent >= RESETS_PER_HOUR {
                return Ok(ResetAsked::Nothing);
            }
            db.prepare(
                "UPDATE email_links SET used_at = ?1
                 WHERE account_id = ?2 AND purpose = 'reset' AND used_at IS NULL",
            )?
            .execute((now, account))?;
            let code = secrets::new_token()?;
            db.prepare(
                "INSERT INTO email_links
                     (code_hash, account_id, purpose, address, password_hash, made_at, expires_at)
                 VALUES (?1, ?2, 'reset', ?3, ?4, ?5, ?6)",
            )?
            .execute((
                secrets::fingerprint(&code),
                account,
                &to,
                &password_hash,
                now,
                now + RESET_LINK_SECONDS,
            ))?;
            activity::record(
                db,
                now,
                Record::new(
                    Event::PasswordResetAsked,
                    Some(AccountId::new(account)),
                    Some(from),
                ),
            )?;
            Ok(ResetAsked::Send { to, code })
        })
        .await
    }

    /// Whether a reset link can still be used, for showing its page. Opening
    /// it changes nothing and counts nothing.
    pub async fn reset_link_is_good(&self, code: &str, now: i64) -> Result<bool, AuthError> {
        if !looks_like_a_code(code) {
            return Ok(false);
        }
        let fingerprint = secrets::fingerprint(code);
        self.read(move |db, _| Ok(usable_reset(db, &fingerprint, now)?.is_some()))
            .await
    }

    /// Sets a new password with a reset link (E2): signs the person out
    /// everywhere, ends half-finished sign-ins, clears wrong tries and "must
    /// choose a new password", keeps two-factor. The link is used up in the
    /// same transaction.
    pub async fn reset_with_link(
        &self,
        code: &str,
        new_password: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<LinkReset, AuthError> {
        if !looks_like_a_code(code) {
            return Ok(LinkReset::NotValid);
        }
        let fingerprint = secrets::fingerprint(code);
        let first = fingerprint.clone();
        let checked = self
            .run(move |db, _| {
                // A usable link is a 256-bit one-time code, not a guess: it
                // is never stopped by the address's wrong tries (someone who
                // mistyped their password a few times is exactly who needs
                // it). Only a link that doesn't work is counted.
                if let Some((_, account)) = usable_reset(db, &first, now)? {
                    return Ok(Ok(account));
                }
                if let Some(wait_seconds) = limits::forgot_wait(db, None, from, now)? {
                    return Ok(Err(LinkReset::TooManyTries { wait_seconds }));
                }
                limits::record_forgot(db, None, from, now)?;
                Ok(Err(LinkReset::NotValid))
            })
            .await?;
        let account = match checked {
            Ok(account) => account,
            Err(outcome) => return Ok(outcome),
        };
        let username = self
            .read(move |db, _| {
                Ok(account_row_by_id(db, AccountId::new(account))?.map(|r| r.username))
            })
            .await?
            .unwrap_or_default();
        if let Err(refused) = password::check_new_password(&username, new_password) {
            return Ok(LinkReset::Refused(refused));
        }
        let new = new_password.to_string();
        let hash = self
            .hash_work(move || password::hash_password(&new))
            .await??;
        self.run(move |db, _| {
            // Checked again inside the transaction that uses it up.
            let Some((link, account)) = usable_reset(db, &fingerprint, now)? else {
                return Ok(LinkReset::NotValid);
            };
            db.prepare(
                "UPDATE accounts SET password_hash = ?1, must_change_password = 0 WHERE id = ?2",
            )?
            .execute((&hash, account))?;
            db.prepare("UPDATE email_links SET used_at = ?1 WHERE id = ?2")?
                .execute((now, link))?;
            end_all_sessions(db, account)?;
            // A reset by email means a member's account may have been taken:
            // its passkeys go too. An admin's stay, like their two-factor
            // code (removing their only second step would let whoever has the
            // mailbox set up their own).
            super::service::forget_member_passkeys(db, account)?;
            db.prepare("DELETE FROM pending_logins WHERE account_id = ?1")?
                .execute([account])?;
            // Every wrong try aimed at this account goes, wherever it came
            // from, so the person can sign in at once with the new password
            // (review of step 16). Tries from the same address aimed at
            // *other* accounts stay: wiping them would let someone with an
            // account of their own guess at others, reset their own
            // password, and guess again.
            limits::clear(db, &account_subject(account))?;
            limits::clear(db, &limits::code_subject(account))?;
            limits::clear_aimed_at(db, account)?;
            settle_alerts(db, AccountId::new(account), now)?;
            activity::record(
                db,
                now,
                Record::new(
                    Event::PasswordResetByEmail,
                    Some(AccountId::new(account)),
                    Some(from),
                ),
            )?;
            Ok(LinkReset::Done)
        })
        .await
    }

    /// "I have no email address: tell an admin" (E3). Every request counts
    /// against the visitor's address, apart from wrong passwords
    /// ([`limits::forgot_wait`]); at most one alert an hour per account.
    pub async fn alert_admins(
        &self,
        username: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<AlertAsked, AuthError> {
        let key = username_key(username.trim());
        self.run(move |db, _| {
            let asked_for = format!("name:{key}");
            if let Some(wait_seconds) = limits::forgot_wait(db, Some(&asked_for), from, now)? {
                return Ok(AlertAsked::TooManyTries { wait_seconds });
            }
            limits::record_forgot(db, Some(&asked_for), from, now)?;
            let Some(row) = account_by_key(db, &key)? else {
                return Ok(AlertAsked::Nothing);
            };
            let id = row.account.id.get();
            // Nothing for an account whose access has ended: the same words
            // and the same cost as for a name nobody has (#315).
            if access_ends::access_ended(db, row.account.id, now)? {
                return Ok(AlertAsked::Nothing);
            }
            let recent: bool = db
                .prepare(
                    "SELECT EXISTS (SELECT 1 FROM admin_alerts
                     WHERE account_id = ?1 AND raised_at > ?2)",
                )?
                .query_row((id, now - ALERT_EVERY_SECONDS), |r| r.get(0))?;
            if recent {
                return Ok(AlertAsked::Nothing);
            }
            db.prepare(
                "INSERT INTO admin_alerts (account_id, raised_at, address) VALUES (?1, ?2, ?3)",
            )?
            .execute((id, now, limits::counted_address(from)))?;
            let for_owner: bool = db
                .prepare("SELECT owner FROM accounts WHERE id = ?1")?
                .query_row([id], |r| r.get(0))?;
            let raised_this_hour: i64 = db
                .prepare("SELECT COUNT(*) FROM admin_alerts WHERE raised_at > ?1")?
                .query_row([now - 60 * 60], |r| r.get(0))?;
            let admins_to_email = if raised_this_hour > ALERT_EMAILS_PER_HOUR {
                Vec::new()
            } else {
                db.prepare(
                    "SELECT email FROM accounts
                     WHERE role = 'admin' AND email IS NOT NULL AND email_confirmed = 1
                       AND id != ?1 ORDER BY username_key",
                )?
                .query_map([id], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?
            };
            activity::record(
                db,
                now,
                Record::new(Event::AdminAlertRaised, None, Some(from)).subject(&row.username),
            )?;
            Ok(AlertAsked::Raised {
                admins_to_email,
                for_owner,
                username: row.username,
            })
        })
        .await
    }

    /// Alerts waiting for an admin, newest first.
    pub async fn alerts(
        &self,
        _who: &AdminSession,
        now: i64,
    ) -> Result<Vec<AdminAlert>, AuthError> {
        self.read(move |db, _| {
            Ok(db
                .prepare(
                    "SELECT a.id, c.username, a.raised_at, a.address, c.owner, c.id
                     FROM admin_alerts a JOIN accounts c ON c.id = a.account_id
                     WHERE a.dismissed_at IS NULL AND a.raised_at > ?1
                     ORDER BY a.id DESC",
                )?
                .query_map([now - ALERT_KEPT_SECONDS], |row| {
                    Ok(AdminAlert {
                        id: row.get(0)?,
                        username: row.get(1)?,
                        raised_at: row.get(2)?,
                        address: row.get(3)?,
                        for_owner: row.get(4)?,
                        account: AccountId::new(row.get(5)?),
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    pub async fn dismiss_alert(
        &self,
        who: &AdminSession,
        id: i64,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let changed = db
                .prepare("UPDATE admin_alerts SET dismissed_at = ?1 WHERE id = ?2 AND dismissed_at IS NULL")?
                .execute((now, id))?;
            if changed > 0 {
                activity::record(db, now, Record::new(Event::AdminAlertDismissed, Some(actor), Some(from)))?;
            }
            Ok(())
        })
        .await
    }
}

/// Settles any waiting alert for this account (its password was reset).
pub(super) fn settle_alerts(db: &Connection, account: AccountId, now: i64) -> rusqlite::Result<()> {
    db.prepare(
        "UPDATE admin_alerts SET dismissed_at = ?1 WHERE account_id = ?2 AND dismissed_at IS NULL",
    )?
    .execute((now, account.get()))?;
    Ok(())
}

/// Whether `code` looks like a code Bottleship makes (64 small hex letters).
fn looks_like_a_code(code: &str) -> bool {
    code.len() == 64
        && code
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// A reset link that can be used: unused, in time, the newest, and for the
/// password and confirmed address the account still has. Gives the link's
/// id and the account.
fn usable_reset(
    db: &Connection,
    fingerprint: &[u8],
    now: i64,
) -> rusqlite::Result<Option<(i64, i64)>> {
    db.prepare(&format!(
        "SELECT l.id, l.account_id FROM email_links l JOIN accounts a ON a.id = l.account_id
         WHERE l.code_hash = ?1 AND l.purpose = 'reset' AND l.used_at IS NULL
           AND l.expires_at > ?2
           AND a.password_hash = l.password_hash
           AND a.email_confirmed = 1 AND a.email = l.address
           AND NOT {ended}",
        ended = access_ends::ended_sql("a", now)
    ))?
    .query_row((fingerprint, now), |row| Ok((row.get(0)?, row.get(1)?)))
    .optional()
}

/// What was typed in an address box: `Ok(None)` when it was left empty
/// (remove the address), `Ok(Some(address))` trimmed, or
/// `Err(NotAnAddress)`.
fn typed_address(typed: Option<&str>) -> Result<Option<String>, EmailChange> {
    match typed.map(str::trim).filter(|typed| !typed.is_empty()) {
        None => Ok(None),
        Some(typed) => crate::mail::parse_address(typed)
            .map(|_| Some(typed.to_string()))
            .ok_or(EmailChange::NotAnAddress),
    }
}

/// How addresses are matched: in lower case, for every alphabet (SQLite's
/// own `lower()` only knows A to Z).
pub(super) fn address_key(address: &str) -> String {
    address.trim().to_lowercase()
}

impl Auth {
    /// How long this address must wait before another first-run restore
    /// try, if it has used up its wrong passphrases.
    pub async fn restore_wait(&self, from: IpAddr, now: i64) -> Result<Option<i64>, AuthError> {
        self.read(move |db, _| {
            Ok(limits::wait_needed(
                db,
                &limits::restore_subject(from),
                limits::limits().per_address,
                now,
            )?)
        })
        .await
    }

    /// Counts a wrong passphrase on the first-run restore against the address.
    pub async fn restore_failed(&self, from: IpAddr, now: i64) -> Result<(), AuthError> {
        self.run(move |db, _| {
            Ok(limits::record_failure(
                db,
                &limits::restore_subject(from),
                now,
            )?)
        })
        .await
    }
}

/// How long the visitor's address must wait before asking for help again.
pub(super) fn email_of(
    db: &Connection,
    account: AccountId,
) -> rusqlite::Result<Option<EmailOnFile>> {
    Ok(db
        .prepare("SELECT email, email_confirmed FROM accounts WHERE id = ?1")?
        .query_row([account.get()], |row| {
            Ok((row.get::<_, Option<String>>(0)?, row.get::<_, bool>(1)?))
        })
        .optional()?
        .and_then(|(address, confirmed)| address.map(|address| EmailOnFile { address, confirmed })))
}

/// Stops every link waiting for this account (its address changed).
pub(super) fn cancel_links(db: &Connection, account: AccountId, now: i64) -> rusqlite::Result<()> {
    db.prepare("UPDATE email_links SET used_at = ?1 WHERE account_id = ?2 AND used_at IS NULL")?
        .execute((now, account.get()))?;
    Ok(())
}

/// Saves (or removes) the address, unconfirmed, cancels waiting links, and
/// makes a new confirm link for it.
fn put_address(
    db: &Connection,
    account: AccountId,
    address: Option<&str>,
    actor: Option<AccountId>,
    from: Option<IpAddr>,
    now: i64,
) -> Result<EmailChange, AuthError> {
    if let (Some(typed), Some(current)) = (address, email_of(db, account)?)
        && current.confirmed
        && address_key(&current.address) == address_key(typed)
    {
        return Ok(EmailChange::Unchanged);
    }
    let Some(address) = address else {
        let had = email_of(db, account)?.is_some();
        db.prepare(
            "UPDATE accounts SET email = NULL, email_key = NULL, email_confirmed = 0 WHERE id = ?1",
        )?
        .execute([account.get()])?;
        cancel_links(db, account, now)?;
        if had {
            activity::record(
                db,
                now,
                Record::new(Event::EmailRemoved, actor, from).subject(&name_of(db, account)?),
            )?;
        }
        return Ok(EmailChange::Removed);
    };
    // Saved even when another account has confirmed it (see
    // [`EmailChange`]): the link it gets can't confirm it.
    db.prepare(
        "UPDATE accounts SET email = ?1, email_key = ?2, email_confirmed = 0 WHERE id = ?3",
    )?
    .execute((address, address_key(address), account.get()))?;
    cancel_links(db, account, now)?;
    let code = secrets::new_token()?;
    db.prepare(
        "INSERT INTO email_links (code_hash, account_id, purpose, address, made_at, expires_at)
         VALUES (?1, ?2, 'confirm', ?3, ?4, ?5)",
    )?
    .execute((
        secrets::fingerprint(&code),
        account.get(),
        address,
        now,
        now + CONFIRM_LINK_SECONDS,
    ))?;
    // Whose address changed, never the address itself.
    activity::record(
        db,
        now,
        Record::new(Event::EmailSet, actor, from).subject(&name_of(db, account)?),
    )?;
    Ok(EmailChange::Saved {
        address: address.to_string(),
        confirm_code: code,
    })
}

fn name_of(db: &Connection, account: AccountId) -> rusqlite::Result<String> {
    db.prepare("SELECT username FROM accounts WHERE id = ?1")?
        .query_row([account.get()], |row| row.get(0))
}
