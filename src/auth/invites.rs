//! Invite links (f47, roadmap step 15): the normal way someone gets an
//! account. An admin makes a link; the person opens it and chooses their own
//! username and password.
//!
//! 2026-11-14: a link always makes a **User** (an admin changes the rank
//! afterwards, so a lost or forwarded link can never give more), it works
//! once, and it lasts 1 day unless the admin picks up to 7. Bottleship keeps only
//! the link's fingerprint.
//!
//! 2026-11-15: a wrong code sent with the join form counts as a try for
//! the visitor's address, on a count of its own, so it never stops anyone
//! signing in; merely opening a link never counts. A link works only while
//! the admin who made it is still an admin.
//!
//! Step 20 (f47): new invites use a short code a person can type (16
//! characters, 80 bits); the link carries the same code. Links made before
//! step 20 (64 hex letters) keep working. Each join is a row in `invite_uses`.
//!
//! 2026-12-18: one invite is one person, always, and the code is always
//! made by Bottleship (never typed in by the admin). A link lasts 1 to 7 days
//! and never has no end. Older invites that let in several people, have no
//! end or have a typed code keep working as they are; new ones can't be made
//! that way.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use super::access_ends;
use super::access_ends::ACCESS_DAYS_MAX;
use super::activity::{self, Event, Record};
use super::directory::{GroupId, Rank, put_in_groups};
use super::limits::{self, invite_name_subject, invite_subject};
use super::password::{self, PasswordRefused};
use super::service::{
    Auth, AuthError, LoggedIn, SpacesAllowed, UsernameRefused, account_by_id, check_username,
    insert_account, name_taken, read_exposure, role_text, store_session,
};
use super::{AdminSession, AfterPassword, PasswordChecked, Role, secrets};

/// How long a new link lasts unless the admin picks otherwise.
pub const INVITE_DAYS_DEFAULT: u8 = 1;
/// The longest a link may last.
pub const INVITE_DAYS_MAX: u8 = 7;
/// Invite emails Bottleship sends in an hour, across the whole site, so a stolen
/// admin session can't be used to send spam.
const INVITE_EMAILS_PER_HOUR: i64 = 10;
const DAY_SECONDS: i64 = 24 * 60 * 60;
/// Used, cancelled and run-out links are kept this long for the waiting
/// list's sake, then deleted when the next link is made.
const KEEP_OLD_SECONDS: i64 = 30 * DAY_SECONDS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InviteId(i64);

impl InviteId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// A link just made. `code` is shown to the admin once and never stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewInvite {
    pub id: InviteId,
    pub code: String,
    pub expires_at: i64,
    pub max_uses: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewInviteOutcome {
    Made(NewInvite),
    /// Days must be from 1 to [`INVITE_DAYS_MAX`].
    DaysRefused,
    /// The account's access must be 1 to [`ACCESS_DAYS_MAX`] days, or no end.
    AccessRefused,
}

/// A link that can be used, as the join page needs to know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InviteOpened {
    /// The invite's row id.
    pub id: i64,
    /// How many days of access it gives, counted from joining; `None` for
    /// no end.
    pub access_days: Option<u16>,
}

/// A link still waiting to be used, for the admin's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteInfo {
    pub id: InviteId,
    /// Who made it, if that account still exists.
    pub made_by: Option<String>,
    pub made_at: i64,
    pub expires_at: i64,
    /// How many people have joined with it so far, and how many may.
    pub uses: i64,
    pub max_uses: i64,
    /// How many days of access the account gets, counted from joining; `None`
    /// means no end.
    pub access_days: Option<u16>,
    /// The groups the new person will be put in, by name.
    pub groups: Vec<String>,
}

/// One person who joined with an invite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteJoin {
    /// Their name when they joined; `None` if the account was deleted since.
    pub username: Option<String>,
    pub used_at: i64,
}

/// How an invite ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteEnd {
    /// Every use was taken.
    UsedUp,
    Cancelled,
    /// Its time ran out.
    RunOut,
    /// The admin who made it is no longer an admin (or was deleted).
    MakerNotAdmin,
}

/// An invite that has ended, for the "used invites" list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedInviteInfo {
    pub id: InviteId,
    pub made_by: Option<String>,
    pub made_at: i64,
    pub ended: InviteEnd,
    pub uses: i64,
    pub max_uses: i64,
    /// Days of access it gave; `None` for no end.
    pub access_days: Option<u16>,
    /// Who joined with it, oldest first.
    pub joins: Vec<InviteJoin>,
}

/// What opening or using a link came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinOutcome {
    /// The account was made and the person is signed in.
    Joined(LoggedIn),
    /// Wrong, used, cancelled or run out: deliberately one answer for all.
    NotValid,
    /// The link is good, but that name is taken. The link stays good.
    NameTaken,
    UsernameRefused(UsernameRefused),
    PasswordRefused(PasswordRefused),
    /// The server has rules to agree to, and the box wasn't ticked for the
    /// version that is current now. Nothing was made or used up.
    RulesNotAgreed,
    TooManyTries {
        wait_seconds: i64,
    },
}

/// Whether a link can be used, before anything is typed into its page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteCheck {
    Good,
    /// Not even shaped like a code (empty, cut short, letters that are never
    /// in one). Never counted.
    NotACode,
    NotValid,
    TooManyTries {
        wait_seconds: i64,
    },
}

/// made_at, expires_at, access_days, set_id of one invite.
type LikeRow = (i64, i64, Option<i64>, Option<i64>);

/// What an earlier invite chose, to fill the make form again ("Make another
/// like this"). The code is never part of it: it is not kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteLike {
    /// How many days the link works, 1 to [`INVITE_DAYS_MAX`]: an older
    /// invite with a longer link (or none) comes back as the safest length.
    pub days: u8,
    pub access_days: Option<u16>,
    pub groups: Vec<GroupId>,
    /// The set of join-page steps it uses (`None`: the standard ones).
    pub set_id: Option<i64>,
}

/// What an admin changes on a waiting invite. The code cannot be changed
/// (only a fingerprint is kept). Accounts already made are not touched.
#[derive(Debug, Clone)]
pub struct InviteEdit {
    pub groups: Vec<GroupId>,
    /// 1 to [`INVITE_DAYS_MAX`], counted from now.
    pub days: u8,
    pub access_days: Option<u16>,
}

/// What came of [`Auth::edit_invite`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteEdited {
    Done,
    /// It was used up, cancelled, run out or never there.
    Gone,
    DaysRefused,
    AccessRefused,
}

/// Stored as `expires_at` by older links that have no end (new ones can't be
/// made that way).
pub const NEVER_EXPIRES: i64 = i64::MAX;

/// When an invite ended, in SQL, for the clean-up and the ended list: a link
/// with no end counts from when it was used or cancelled, and stays while it
/// is still waiting. `i` is the table's name or alias with a dot, or empty.
fn ended_at_sql(i: &str) -> String {
    format!(
        "CASE WHEN {i}expires_at = {NEVER_EXPIRES} AND {i}used_at IS NULL AND {i}cancelled_at IS NULL \
         THEN {NEVER_EXPIRES} \
         ELSE MAX(CASE WHEN {i}expires_at = {NEVER_EXPIRES} THEN 0 ELSE {i}expires_at END, \
                  COALESCE({i}used_at, 0), COALESCE({i}cancelled_at, 0)) END"
    )
}

impl Auth {
    /// Makes an invite for one person that lasts `days` (1 to 7) and puts
    /// them in `groups`. The account it makes lasts `access_days` (1 to 3650)
    /// from joining, or has no end (`None`). The code is always made here.
    pub async fn make_invite(
        &self,
        who: &AdminSession,
        groups: Vec<GroupId>,
        days: u8,
        access_days: Option<u16>,
        from: IpAddr,
        now: i64,
    ) -> Result<NewInviteOutcome, AuthError> {
        if !(1..=INVITE_DAYS_MAX).contains(&days) {
            return Ok(NewInviteOutcome::DaysRefused);
        }
        let expires_at = now + i64::from(days) * DAY_SECONDS;
        let max_uses = 1_i64;
        if access_days.is_some_and(|days| !(1..=ACCESS_DAYS_MAX).contains(&days)) {
            return Ok(NewInviteOutcome::AccessRefused);
        }
        let code = secrets::invite_code()?;
        let fingerprint = secrets::fingerprint(&code);
        let actor = who.account_id();
        let ended = ended_at_sql("");
        let id = self
            .run(move |db, _| {
                db.prepare(&format!("DELETE FROM invites WHERE {ended} < ?1"))?
                    .execute([now - KEEP_OLD_SECONDS])?;
                db.prepare(
                    "INSERT INTO invites
                         (code_hash, made_by, made_at, expires_at, max_uses, access_days)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )?
                .execute((
                    &fingerprint,
                    actor.get(),
                    now,
                    expires_at,
                    max_uses,
                    access_days.map(i64::from),
                ))?;
                let id = db.last_insert_rowid();
                let mut add = db.prepare(
                    "INSERT OR IGNORE INTO invite_groups (invite_id, group_id)
                     SELECT ?1, id FROM groups WHERE id = ?2",
                )?;
                for group in &groups {
                    add.execute((id, group.get()))?;
                }
                // No grammar here ("1 days" would read badly): the log page
                // shows the value as it is. The code itself is never logged.
                let access = match access_days {
                    Some(1) => "access: 1 day".to_string(),
                    Some(days) => format!("access: {days} days"),
                    None => "access: no end".to_string(),
                };
                let lasts = format!("days: {days}, uses: 1, {access}");
                activity::record(
                    db,
                    now,
                    Record::new(Event::InviteMade, Some(actor), Some(from)).change("", &lasts),
                )?;
                Ok(InviteId::new(id))
            })
            .await?;
        Ok(NewInviteOutcome::Made(NewInvite {
            id,
            code,
            expires_at,
            max_uses,
        }))
    }

    /// What invite `id` chose, so the form can be filled the same way. The
    /// link time is the nearest the form offers (it was made for that long,
    /// not for what is left of it).
    pub async fn invite_like(
        &self,
        _who: &AdminSession,
        id: InviteId,
    ) -> Result<Option<InviteLike>, AuthError> {
        self.read(move |db, _| {
            let row: Option<LikeRow> = db
                .prepare(
                    "SELECT made_at, expires_at, access_days, set_id FROM invites WHERE id = ?1",
                )?
                .query_row([id.get()], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .optional()?;
            let Some((made_at, expires_at, access_days, set_id)) = row else {
                return Ok(None);
            };
            // An older link with no end, or one longer than a week, comes back
            // as the safest length.
            let days = if expires_at == NEVER_EXPIRES {
                INVITE_DAYS_DEFAULT
            } else {
                let days = (expires_at - made_at) / DAY_SECONDS;
                u8::try_from(days.clamp(1, i64::from(INVITE_DAYS_MAX)))
                    .unwrap_or(INVITE_DAYS_DEFAULT)
            };
            let groups = db
                .prepare("SELECT group_id FROM invite_groups WHERE invite_id = ?1")?
                .query_map([id.get()], |row| row.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<i64>>>()?
                .into_iter()
                .map(GroupId::new)
                .collect();
            Ok(Some(InviteLike {
                days,
                access_days: days_from(access_days),
                groups,
                set_id,
            }))
        })
        .await
    }

    /// Changes a waiting invite in place: how long the link works (from now),
    /// how long their access lasts and their groups. How many people may use
    /// it stays as it was. It applies to people who join afterwards; accounts
    /// already made stay as they are.
    pub async fn edit_invite(
        &self,
        who: &AdminSession,
        id: InviteId,
        edit: InviteEdit,
        from: IpAddr,
        now: i64,
    ) -> Result<InviteEdited, AuthError> {
        let InviteEdit {
            groups,
            days,
            access_days,
        } = edit;
        if !(1..=INVITE_DAYS_MAX).contains(&days) {
            return Ok(InviteEdited::DaysRefused);
        }
        let expires_at = now + i64::from(days) * DAY_SECONDS;
        if access_days.is_some_and(|days| !(1..=ACCESS_DAYS_MAX).contains(&days)) {
            return Ok(InviteEdited::AccessRefused);
        }
        let actor = who.account_id();
        self.run(move |db, _| {
            let waiting: bool = db
                .prepare(
                    "SELECT EXISTS (SELECT 1 FROM invites i
                      WHERE i.id = ?1 AND i.used_at IS NULL AND i.cancelled_at IS NULL
                        AND i.expires_at > ?2)",
                )?
                .query_row((id.get(), now), |row| row.get(0))?;
            if !waiting {
                return Ok(InviteEdited::Gone);
            }
            db.prepare("UPDATE invites SET expires_at = ?2, access_days = ?3 WHERE id = ?1")?
                .execute((id.get(), expires_at, access_days.map(i64::from)))?;
            db.prepare("DELETE FROM invite_groups WHERE invite_id = ?1")?
                .execute([id.get()])?;
            let mut add = db.prepare(
                "INSERT OR IGNORE INTO invite_groups (invite_id, group_id)
                 SELECT ?1, id FROM groups WHERE id = ?2",
            )?;
            for group in &groups {
                add.execute((id.get(), group.get()))?;
            }
            activity::record(
                db,
                now,
                Record::new(Event::InviteEdited, Some(actor), Some(from)),
            )?;
            Ok(InviteEdited::Done)
        })
        .await
    }

    /// Links not yet used, cancelled or run out, newest first.
    pub async fn waiting_invites(
        &self,
        _who: &AdminSession,
        now: i64,
    ) -> Result<Vec<InviteInfo>, AuthError> {
        self.read(move |db, _| {
            let mut found = db.prepare(
                "SELECT i.id, a.username, i.made_at, i.expires_at, i.max_uses,
                        (SELECT COUNT(*) FROM invite_uses u WHERE u.invite_id = i.id),
                        i.access_days
                 FROM invites i
                 JOIN accounts a ON a.id = i.made_by
                 WHERE i.used_at IS NULL AND i.cancelled_at IS NULL AND i.expires_at > ?1
                 AND a.role = ?2
                 ORDER BY i.id DESC",
            )?;
            let rows = found
                .query_map((now, role_text(Role::Admin)), |row| {
                    Ok(WaitingRow {
                        id: row.get(0)?,
                        made_by: row.get(1)?,
                        made_at: row.get(2)?,
                        expires_at: row.get(3)?,
                        max_uses: row.get(4)?,
                        uses: row.get(5)?,
                        access_days: days_from(row.get(6)?),
                    })
                })?
                .collect::<rusqlite::Result<Vec<WaitingRow>>>()?;
            let mut names = db.prepare(
                "SELECT g.name FROM invite_groups ig JOIN groups g ON g.id = ig.group_id
                 WHERE ig.invite_id = ?1 ORDER BY g.name_key",
            )?;
            let mut waiting = Vec::with_capacity(rows.len());
            for row in rows {
                let groups = names
                    .query_map([row.id], |found| found.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?;
                waiting.push(InviteInfo {
                    id: InviteId::new(row.id),
                    made_by: row.made_by,
                    made_at: row.made_at,
                    expires_at: row.expires_at,
                    uses: row.uses,
                    max_uses: row.max_uses,
                    access_days: row.access_days,
                    groups,
                });
            }
            Ok(waiting)
        })
        .await
    }

    /// Invites that ended in the last 30 days (used up, cancelled or run
    /// out), with who joined with each, newest first, at most 100.
    pub async fn used_invites(
        &self,
        _who: &AdminSession,
        now: i64,
    ) -> Result<Vec<UsedInviteInfo>, AuthError> {
        self.read(move |db, _| {
            let mut found = db.prepare(&format!(
                "SELECT i.id, a.username, i.made_at, i.used_at, i.cancelled_at, i.max_uses,
                        (SELECT COUNT(*) FROM invite_uses u WHERE u.invite_id = i.id), i.expires_at,
                        i.access_days
                 FROM invites i LEFT JOIN accounts a ON a.id = i.made_by
                 WHERE (i.used_at IS NOT NULL OR i.cancelled_at IS NOT NULL
                        OR i.expires_at <= ?1 OR a.role IS NOT ?2)
                 AND {ended} > ?3
                 ORDER BY i.id DESC",
                ended = ended_at_sql("i."),
            ))?;
            let rows = found
                .query_map(
                    (now, role_text(Role::Admin), now - KEEP_OLD_SECONDS),
                    |row| {
                        let used_at: Option<i64> = row.get(3)?;
                        let cancelled_at: Option<i64> = row.get(4)?;
                        let ended = if used_at.is_some() {
                            InviteEnd::UsedUp
                        } else if cancelled_at.is_some() {
                            InviteEnd::Cancelled
                        } else if row.get::<_, i64>(7)? <= now {
                            InviteEnd::RunOut
                        } else {
                            InviteEnd::MakerNotAdmin
                        };
                        Ok(UsedInviteInfo {
                            id: InviteId::new(row.get(0)?),
                            made_by: row.get(1)?,
                            made_at: row.get(2)?,
                            ended,
                            max_uses: row.get(5)?,
                            uses: row.get(6)?,
                            access_days: days_from(row.get(8)?),
                            joins: Vec::new(),
                        })
                    },
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut joins = db.prepare(
                "SELECT CASE WHEN account_id IS NULL THEN NULL ELSE username END, used_at
                 FROM invite_uses WHERE invite_id = ?1 ORDER BY used_at, rowid",
            )?;
            let mut ended = Vec::with_capacity(rows.len());
            for mut invite in rows {
                invite.joins = joins
                    .query_map([invite.id.get()], |row| {
                        Ok(InviteJoin {
                            username: row.get(0)?,
                            used_at: row.get(1)?,
                        })
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                ended.push(invite);
            }
            Ok(ended)
        })
        .await
    }

    /// Stops a link from working. Nothing happens if it was already used.
    pub async fn cancel_invite(
        &self,
        who: &AdminSession,
        id: InviteId,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let changed = db
                .prepare(
                    "UPDATE invites SET cancelled_at = ?1
                     WHERE id = ?2 AND used_at IS NULL AND cancelled_at IS NULL",
                )?
                .execute((now, id.get()))?;
            if changed > 0 {
                activity::record(
                    db,
                    now,
                    Record::new(Event::InviteCancelled, Some(actor), Some(from)),
                )?;
            }
            Ok(())
        })
        .await
    }

    /// For the join page: whether the link in its address can be used.
    /// Opening a link is never counted as a try.
    pub async fn check_invite(
        &self,
        code: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<InviteCheck, AuthError> {
        self.look_up_invite(code, from, now, Count::No).await
    }

    /// For the type-a-code form (a POST, which passes the cross-site check):
    /// like [`Auth::check_invite`], but a wrong code counts as a try.
    pub async fn check_typed_invite(
        &self,
        code: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<InviteCheck, AuthError> {
        self.look_up_invite(code, from, now, Count::Yes).await
    }

    async fn look_up_invite(
        &self,
        code: &str,
        from: IpAddr,
        now: i64,
        count: Count,
    ) -> Result<InviteCheck, AuthError> {
        let Some(code) = normalise_code(code) else {
            return Ok(InviteCheck::NotACode);
        };
        let fingerprint = secrets::fingerprint(&code);
        let usable = match count {
            Count::No => {
                self.read(move |db, _| usable_invite(db, &fingerprint, from, now, Count::No))
                    .await?
            }
            Count::Yes => {
                self.run(move |db, _| usable_invite(db, &fingerprint, from, now, Count::Yes))
                    .await?
            }
        };
        Ok(match usable {
            Usable::Yes(_) => InviteCheck::Good,
            Usable::No => InviteCheck::NotValid,
            Usable::Wait(wait_seconds) => InviteCheck::TooManyTries { wait_seconds },
        })
    }

    /// Counts one invite email against the hourly limit. `false` means the
    /// limit is reached and nothing should be sent.
    pub async fn count_invite_email(&self, now: i64) -> Result<bool, AuthError> {
        self.run(move |db, _| {
            db.prepare("DELETE FROM invite_emails WHERE sent_at <= ?1")?
                .execute([now - 60 * 60])?;
            let sent: i64 = db
                .prepare("SELECT COUNT(*) FROM invite_emails")?
                .query_row([], |row| row.get(0))?;
            if sent >= INVITE_EMAILS_PER_HOUR {
                return Ok(false);
            }
            db.prepare("INSERT INTO invite_emails (sent_at) VALUES (?1)")?
                .execute([now])?;
            Ok(true)
        })
        .await
    }

    /// Notes in the activity log (never the address) that an invite email
    /// went out. Called only once sending worked.
    pub async fn note_invite_emailed(
        &self,
        who: &AdminSession,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            activity::record(
                db,
                now,
                Record::new(Event::InviteEmailed, Some(actor), Some(from)),
            )?;
            Ok(())
        })
        .await
    }

    /// The invite a code belongs to, if it can still be used (never counted
    /// as a try): for showing which apps joining makes accounts in.
    pub async fn invite_for_code(
        &self,
        code: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<Option<InviteOpened>, AuthError> {
        let Some(code) = normalise_code(code) else {
            return Ok(None);
        };
        let fingerprint = secrets::fingerprint(&code);
        self.read(move |db, _| {
            Ok(
                match usable_invite(db, &fingerprint, from, now, Count::No)? {
                    Usable::Yes(invite) => Some(invite),
                    _ => None,
                },
            )
        })
        .await
    }

    /// Makes the account a link invites, and signs the person in. The link
    /// is used up in the same transaction that makes the account, so two
    /// people racing with one link make one account.
    pub async fn join_with_invite(
        &self,
        code: &str,
        username: &str,
        password: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<JoinOutcome, AuthError> {
        self.join_agreeing(code, username, password, None, from, now)
            .await
    }

    /// [`Self::join_with_invite`] for a person who ticked the rules: `agreed`
    /// is the version of the rules they ticked (`None`: no tick). When the
    /// server has rules, no account is made without the current version, and
    /// the agreement is kept in the same transaction as the account.
    pub async fn join_agreeing(
        &self,
        code: &str,
        username: &str,
        password: &str,
        agreed: Option<i64>,
        from: IpAddr,
        now: i64,
    ) -> Result<JoinOutcome, AuthError> {
        self.join_with_spaces(
            code,
            username,
            password,
            agreed,
            SpacesAllowed::No,
            from,
            now,
        )
        .await
    }

    /// [`Self::join_agreeing`], where `spaces` says whether the new name may
    /// have spaces (the join page asks [`SpacesAllowed::for_new_names`]).
    #[expect(
        clippy::too_many_arguments,
        reason = "each is a separate thing the person typed or the page knows"
    )]
    pub async fn join_with_spaces(
        &self,
        code: &str,
        username: &str,
        password: &str,
        agreed: Option<i64>,
        spaces: SpacesAllowed,
        from: IpAddr,
        now: i64,
    ) -> Result<JoinOutcome, AuthError> {
        let Some(code) = normalise_code(code) else {
            return Ok(JoinOutcome::NotValid);
        };
        let fingerprint = secrets::fingerprint(&code);
        let username = username.trim().to_string();

        // The link first: a stranger without one never costs a slow hash.
        let first = fingerprint.clone();
        let wanted = username.clone();
        let checked = self
            .run(move |db, _| {
                let usable = usable_invite(db, &first, from, now, Count::Yes)?;
                if !matches!(usable, Usable::Yes(_)) {
                    return Ok((usable, false));
                }
                // A good code must not let anyone list who has an account:
                // taken names are counted apart (and loosely), and the wait
                // is checked before the answer says taken or free.
                if let Some(wait) = name_wait(db, from, now)? {
                    return Ok((Usable::Wait(wait), false));
                }
                // A taken name is found before the slow hash, so a link
                // can't be used to keep the server hashing.
                let taken = name_taken(db, &wanted)?;
                if taken {
                    limits::record_failure(db, &invite_name_subject(from), now)?;
                }
                Ok((usable, taken))
            })
            .await?;
        let (checked, taken) = checked;
        if taken {
            return Ok(JoinOutcome::NameTaken);
        }
        match checked {
            Usable::Yes(_) => {}
            Usable::No => return Ok(JoinOutcome::NotValid),
            Usable::Wait(wait_seconds) => return Ok(JoinOutcome::TooManyTries { wait_seconds }),
        }
        if let Err(refused) = check_username(&username, spaces) {
            return Ok(JoinOutcome::UsernameRefused(refused));
        }
        if let Err(refused) = password::check_new_password(&username, password) {
            return Ok(JoinOutcome::PasswordRefused(refused));
        }
        // Rules before the slow hash (checked again inside the transaction).
        let early = self
            .read(move |db, _| Ok(crate::welcome_rules::get(db)?))
            .await?;
        if !crate::welcome_rules::agreed_ok(&early, agreed) {
            return Ok(JoinOutcome::RulesNotAgreed);
        }
        let password = password.to_string();
        let hash = self
            .hash_work(move || password::hash_password(&password))
            .await??;

        self.run(move |db, _| {
            // Checked again inside the transaction that uses it up.
            let opened = match usable_invite(db, &fingerprint, from, now, Count::Yes)? {
                Usable::Yes(invite) => invite,
                Usable::No => return Ok(JoinOutcome::NotValid),
                Usable::Wait(wait_seconds) => {
                    return Ok(JoinOutcome::TooManyTries { wait_seconds });
                }
            };
            if name_taken(db, &username)? {
                // Someone took it while the password was being hashed.
                limits::record_failure(db, &invite_name_subject(from), now)?;
                return Ok(JoinOutcome::NameTaken);
            }
            // Read inside this transaction, so rules changed a moment ago
            // are the ones checked, and no account exists without the tick.
            let rules = crate::welcome_rules::get(db)?;
            if !crate::welcome_rules::agreed_ok(&rules, agreed) {
                return Ok(JoinOutcome::RulesNotAgreed);
            }
            let invite = opened.id;
            let rank = Rank::User;
            let id = insert_account(db, &username, &hash, Role::Member, rank.member_key(), now)?;
            if rules.needs_agreement() {
                crate::welcome_rules::agree(db, id.get(), rules.version, now)?;
            }
            // The end is counted from joining (as Wizarr does), not from when
            // the link was made. No warning email at once for a short stay.
            access_ends::put_end(
                db,
                id,
                access_ends::end_for_days(opened.access_days, now),
                now,
            )?;
            let groups: Vec<GroupId> = db
                .prepare("SELECT group_id FROM invite_groups WHERE invite_id = ?1")?
                .query_map([invite], |row| row.get(0).map(GroupId::new))?
                .collect::<rusqlite::Result<_>>()?;
            put_in_groups(db, id, &groups)?;
            db.prepare(
                "INSERT INTO invite_uses (invite_id, account_id, username, used_at)
                 VALUES (?1, ?2, ?3, ?4)",
            )?
            .execute((invite, id.get(), &username, now))?;
            // The join that takes the last use ends the invite.
            db.prepare(
                "UPDATE invites SET used_at = ?1 WHERE id = ?2 AND max_uses > 0 AND max_uses <=
                 (SELECT COUNT(*) FROM invite_uses WHERE invite_id = ?2)",
            )?
            .execute((now, invite))?;
            activity::record(
                db,
                now,
                Record::new(Event::InviteUsed, Some(id), Some(from)).subject(&username),
            )?;
            let Some(account) = account_by_id(db, id)? else {
                return Err(AuthError::Interrupted);
            };
            // A new User has no two-factor, so the password is the whole
            // sign-in; anything else would be a bug, not a visitor's doing.
            match PasswordChecked::for_account(account).next(read_exposure(db)?) {
                AfterPassword::Complete(done) => {
                    // A new account has no end; if the proof ever fails it
                    // is a bug, not a visitor.
                    let Some(open) = access_ends::check(db, id, now)? else {
                        return Err(AuthError::Interrupted);
                    };
                    Ok(JoinOutcome::Joined(store_session(
                        db, done, open, from, now,
                    )?))
                }
                AfterPassword::CodeNeeded(_)
                | AfterPassword::SetUpNeeded(_)
                | AfterPassword::PasskeyNeeded => Err(AuthError::Interrupted),
            }
        })
        .await
    }
}

enum Usable {
    Yes(InviteOpened),
    No,
    Wait(i64),
}

/// One waiting invite as the database gives it.
struct WaitingRow {
    id: i64,
    made_by: Option<String>,
    made_at: i64,
    expires_at: i64,
    max_uses: i64,
    uses: i64,
    access_days: Option<u16>,
}

/// An invite's stored access days (the database keeps them within range).
fn days_from(stored: Option<i64>) -> Option<u16> {
    stored.and_then(|days| u16::try_from(days).ok())
}

/// Reads what was typed or linked as a code Bottleship makes, or `None`. Codes
/// made before step 20 (64 small hex letters) are kept as they are; newer
/// ones are 16 characters, read forgivingly (see
/// [`secrets::read_invite_code`]). Nothing shorter is a code (an admin can no
/// longer choose their own), so a short guess is never even looked up. A bare
/// visit, a cut-short link or a typo in the alphabet is not a guess, so it
/// isn't counted.
fn normalise_code(typed: &str) -> Option<String> {
    let old = typed.len() == 64
        && typed
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if old {
        return Some(typed.to_string());
    }
    secrets::read_invite_code(typed)
}

/// How long this address must wait before trying more names, if at all.
fn name_wait(db: &Connection, from: IpAddr, now: i64) -> Result<Option<i64>, AuthError> {
    Ok(limits::wait_needed(
        db,
        &invite_name_subject(from),
        limits::invite_name_limit(),
        now,
    )?)
}

/// Looks the link up, counting a wrong one against the address if `count`.
fn usable_invite(
    db: &Connection,
    fingerprint: &[u8],
    from: IpAddr,
    now: i64,
    count: Count,
) -> Result<Usable, AuthError> {
    let subject = invite_subject(from);
    if let Some(wait) = limits::wait_needed(db, &subject, limits::limits().per_address, now)? {
        return Ok(Usable::Wait(wait));
    }
    // A link works only while the admin who made it is still an admin
    // (2026-11-15): removing or demoting an admin ends their links at once.
    // One person per invite, and a time: an older link with no end or no
    // limit on people (never made in a release) no longer opens.
    let found: Option<InviteOpened> = db
        .prepare(
            "SELECT i.id, i.access_days FROM invites i JOIN accounts a ON a.id = i.made_by
             WHERE i.code_hash = ?1 AND i.used_at IS NULL AND i.cancelled_at IS NULL
             AND i.expires_at > ?2 AND i.expires_at < ?4 AND a.role = ?3
             AND (SELECT COUNT(*) FROM invite_uses u WHERE u.invite_id = i.id) < i.max_uses",
        )?
        .query_row(
            (fingerprint, now, role_text(Role::Admin), NEVER_EXPIRES),
            |row| {
                Ok(InviteOpened {
                    id: row.get(0)?,
                    access_days: days_from(row.get(1)?),
                })
            },
        )
        .optional()?;
    match found {
        Some(id) => Ok(Usable::Yes(id)),
        None => {
            if count == Count::Yes {
                limits::record_failure(db, &subject, now)?;
            }
            Ok(Usable::No)
        }
    }
}

/// Whether a wrong code counts as a try.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Count {
    /// Sending the join form (a POST, which passes the cross-site check).
    Yes,
    /// Opening the link (a GET): never counted, so a page elsewhere can't
    /// use up anyone's tries by making their browser open made-up links.
    No,
}
