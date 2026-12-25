//! What each person has seen of "What's new" (#491), and the two switches:
//! the site's (Settings → General) and each person's own (their account
//! page). What to show is decided in [`crate::whats_new`].

use std::net::IpAddr;

use rusqlite::OptionalExtension;

use super::activity::{self, Event, Record};
use super::service::{Auth, AuthError};
use super::settings;
use super::{AccountId, AdminSession, UserSession};
use crate::whats_new::{self, Notes};

const SITE_KEY: &str = "whats_new";

impl Auth {
    /// The notes to show this person now, newest first; empty for none. Read
    /// on every page for someone signed in, so it only reads, except once
    /// per account: an account with nothing seen yet was made on the running
    /// version (older accounts were given a version by migration 126), so it
    /// is marked as having seen this version and shows nothing. Only a later
    /// version's notes reach it.
    pub async fn whats_new_for(
        &self,
        who: AccountId,
        is_admin: bool,
    ) -> Result<Vec<&'static Notes>, AuthError> {
        let (notes, brand_new) = self
            .read(move |db, _| {
                if settings::read_value(db, SITE_KEY)?.as_deref() == Some("off") {
                    return Ok((Vec::new(), false));
                }
                let row: Option<(Option<String>, bool)> = db
                    .prepare("SELECT whats_new_seen, whats_new_off FROM accounts WHERE id = ?1")?
                    .query_row([who.get()], |row| Ok((row.get(0)?, row.get(1)?)))
                    .optional()?;
                Ok(match row {
                    Some((None, _)) => (Vec::new(), true),
                    Some((seen, false)) => (
                        whats_new::to_show(seen.as_deref(), crate::VERSION, is_admin),
                        false,
                    ),
                    Some((_, true)) | None => (Vec::new(), false),
                })
            })
            .await?;
        if brand_new && let Some(running) = whats_new::plain_version(crate::VERSION) {
            self.run(move |db, _| {
                db.execute(
                    "UPDATE accounts SET whats_new_seen = ?2
                     WHERE id = ?1 AND whats_new_seen IS NULL",
                    (who.get(), running.to_string()),
                )?;
                Ok(())
            })
            .await?;
        }
        Ok(notes)
    }

    /// **Got it**: this person has seen the running version's notes. Never
    /// moves what they saw back to an older version.
    pub async fn whats_new_seen(&self, who: &UserSession) -> Result<(), AuthError> {
        let id = who.account_id();
        self.run(move |db, _| {
            let stored: Option<String> = db
                .prepare("SELECT whats_new_seen FROM accounts WHERE id = ?1")?
                .query_row([id.get()], |row| row.get(0))
                .optional()?
                .flatten();
            if whats_new::moves_up(stored.as_deref(), crate::VERSION)
                && let Some(running) = whats_new::plain_version(crate::VERSION)
            {
                db.execute(
                    "UPDATE accounts SET whats_new_seen = ?2 WHERE id = ?1",
                    (id.get(), running.to_string()),
                )?;
            }
            Ok(())
        })
        .await
    }

    /// Whether this person wants the window (their own switch).
    pub async fn whats_new_wanted(&self, who: AccountId) -> Result<bool, AuthError> {
        self.read(move |db, _| {
            Ok(db
                .prepare("SELECT whats_new_off FROM accounts WHERE id = ?1")?
                .query_row([who.get()], |row| row.get::<_, bool>(0))
                .optional()?
                != Some(true))
        })
        .await
    }

    /// This person's own switch. Only their own session can ask.
    pub async fn set_whats_new_wanted(
        &self,
        who: &UserSession,
        wanted: bool,
    ) -> Result<(), AuthError> {
        let id = who.account_id();
        self.run(move |db, _| {
            db.execute(
                "UPDATE accounts SET whats_new_off = ?2 WHERE id = ?1",
                (id.get(), !wanted),
            )?;
            Ok(())
        })
        .await
    }

    /// The site's switch: on unless an admin switched it off.
    pub async fn whats_new_on(&self) -> Result<bool, AuthError> {
        self.read(move |db, _| Ok(settings::read_value(db, SITE_KEY)?.as_deref() != Some("off")))
            .await
    }

    /// Switches the window on or off for everyone, in the activity log.
    pub async fn set_whats_new_on(
        &self,
        who: &AdminSession,
        on: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let word = if on { "on" } else { "off" };
            let before = settings::read_value(db, SITE_KEY)?;
            if before.as_deref().unwrap_or("on") != word {
                settings::write_value(db, SITE_KEY, word)?;
                activity::record(
                    db,
                    now,
                    Record::new(Event::SettingChanged, Some(actor), Some(from))
                        .subject(SITE_KEY)
                        .change(before.as_deref().unwrap_or("on"), word),
                )?;
            }
            Ok(())
        })
        .await
    }
}
