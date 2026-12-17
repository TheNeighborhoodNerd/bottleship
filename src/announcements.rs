//! Announcement banners (roadmap step 22, f15): a short message at the top
//! of Bottleship's pages for a while, for everyone, for signed-in people, or for
//! chosen groups.
//!
//! The words are plain text: no links, no HTML, and no control or invisible
//! characters (they are removed before saving). Who sees one follows the
//! one access check ([`crate::access::may_see`]); a banner for a group is
//! never shown to anyone outside it, and with every group gone it is shown
//! to nobody (it fails closed).
//!
//! A banner shows between its start and end times. After its end it stops
//! showing, and it is deleted 30 days later.

use rusqlite::{Connection, OptionalExtension};

use crate::access::{Viewer, Visibility, may_see};
use crate::auth::{AdminSession, AuthError, GroupId};
use crate::db::Db;
use crate::hub_site::HubSiteId;

/// The longest message, in characters.
pub const MAX_MESSAGE_CHARS: usize = 300;
/// How far ahead an announcement may end, in days.
pub const MAX_DAYS_AHEAD: i64 = 90;
/// How many may be live or waiting at one time.
pub const MAX_AT_ONCE: i64 = 20;
/// How long an ended announcement is kept, in days.
pub const KEEP_AFTER_END_DAYS: i64 = 30;

const DAY: i64 = 24 * 60 * 60;

/// What kind of message it is. Shown in words, never by colour alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Information,
    Warning,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Information => "information",
            Self::Warning => "warning",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "information" => Some(Self::Information),
            "warning" => Some(Self::Warning),
            _ => None,
        }
    }
}

/// Who sees an announcement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    Everyone,
    SignedIn,
    Groups(Vec<GroupId>),
}

impl Audience {
    fn key(&self) -> &'static str {
        match self {
            Self::Everyone => "everyone",
            Self::SignedIn => "signed_in",
            Self::Groups(_) => "groups",
        }
    }

    fn visibility(&self) -> Visibility {
        match self {
            Self::Everyone => Visibility::Everyone,
            Self::SignedIn => Visibility::SignedIn,
            Self::Groups(groups) => Visibility::Groups(groups.clone()),
        }
    }
}

/// What an admin typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAnnouncement {
    pub message: String,
    pub kind: Kind,
    pub audience: Audience,
    /// `None`: now.
    pub starts_at: Option<i64>,
    /// `None`: the admin gave no end time (refused).
    pub ends_at: Option<i64>,
}

/// Why an announcement was refused. Several can apply at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    MessageMissing,
    MessageTooLong,
    EndMissing,
    EndInThePast,
    EndTooFar,
    EndBeforeStart,
    TooMany,
}

/// One announcement, as the admin sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announcement {
    pub id: i64,
    pub message: String,
    pub kind: Kind,
    pub audience: Audience,
    pub starts_at: i64,
    pub ends_at: i64,
    /// When an admin ended it early.
    pub ended_at: Option<i64>,
}

/// Where an announcement is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Waiting for its start time.
    Waiting,
    Showing,
    /// Its end time passed, or an admin ended it.
    Over,
}

impl Announcement {
    pub fn stage(&self, now: i64) -> Stage {
        if self.ended_at.is_some() || self.ends_at <= now {
            Stage::Over
        } else if self.starts_at > now {
            Stage::Waiting
        } else {
            Stage::Showing
        }
    }
}

/// Removes what a message must not hold: control characters (a line break
/// becomes a space), and invisible or direction-changing characters that
/// could hide or reorder words. Spaces are squeezed and the ends trimmed.
pub fn tidy_message(typed: &str) -> String {
    let cleaned: String = typed
        .chars()
        .filter_map(|c| {
            if c.is_whitespace() {
                Some(' ')
            } else if c.is_control() || is_invisible(c) {
                None
            } else {
                Some(c)
            }
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
        | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// Checks what was typed. Gives the tidied message, or every problem.
pub fn check(new: &NewAnnouncement, now: i64) -> Result<(String, i64, i64), Vec<Refused>> {
    let message = tidy_message(&new.message);
    let mut problems = Vec::new();
    if message.is_empty() {
        problems.push(Refused::MessageMissing);
    } else if message.chars().count() > MAX_MESSAGE_CHARS {
        problems.push(Refused::MessageTooLong);
    }
    let starts = new.starts_at.unwrap_or(now);
    let mut ends = 0;
    match new.ends_at {
        None => problems.push(Refused::EndMissing),
        Some(end) => {
            ends = end;
            if end <= now {
                problems.push(Refused::EndInThePast);
            } else if end > now + MAX_DAYS_AHEAD * DAY {
                problems.push(Refused::EndTooFar);
            } else if end <= starts {
                problems.push(Refused::EndBeforeStart);
            }
        }
    }
    if problems.is_empty() {
        Ok((message, starts, ends))
    } else {
        Err(problems)
    }
}

/// The announcements, kept in the same database.
#[derive(Clone)]
pub struct Announcements {
    db: Db,
    /// The site being shown or edited: the main site unless [`Self::in_site`].
    site: HubSiteId,
}

impl Announcements {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            site: HubSiteId::MAIN,
        }
    }

    /// The same, for one site of the hub.
    pub fn in_site(mut self, site: HubSiteId) -> Self {
        self.site = site;
        self
    }

    /// Adds one. Gives its number, or what was wrong.
    pub async fn add(
        &self,
        who: &AdminSession,
        new: NewAnnouncement,
        now: i64,
    ) -> Result<Result<(i64, String), Vec<Refused>>, AuthError> {
        let site = self.site;
        let maker = who.account_id().get();
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let (message, starts, ends) = match check(&new, now) {
                    Ok(good) => good,
                    Err(problems) => return Ok(Err(problems)),
                };
                let waiting: i64 = transaction.query_row(
                    "SELECT COUNT(*) FROM announcements
                     WHERE ended_at IS NULL AND ends_at > ?1 AND hub_site_id = ?2",
                    (now, site),
                    |row| row.get(0),
                )?;
                if waiting >= MAX_AT_ONCE {
                    return Ok(Err(vec![Refused::TooMany]));
                }
                transaction
                    .prepare(
                        "INSERT INTO announcements
                         (message, kind, visibility, starts_at, ends_at, made_by, made_at, hub_site_id)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    )?
                    .execute((
                        &message,
                        new.kind.key(),
                        new.audience.key(),
                        starts,
                        ends,
                        maker,
                        now,
                        site,
                    ))?;
                let id = transaction.last_insert_rowid();
                if let Audience::Groups(groups) = &new.audience {
                    let mut add = transaction.prepare(
                        "INSERT OR IGNORE INTO announcement_groups (announcement_id, group_id)
                         SELECT ?1, id FROM groups WHERE id = ?2",
                    )?;
                    for group in groups {
                        add.execute((id, group.get()))?;
                    }
                }
                transaction.commit()?;
                Ok(Ok((id, message)))
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Every announcement that is waiting, showing, or ended and not yet
    /// deleted, newest first.
    pub async fn all(&self) -> Result<Vec<Announcement>, AuthError> {
        let site = self.site;
        self.db
            .read(move |connection| read_all(connection, site, None))
            .await
            .map_err(AuthError::Db)
    }

    /// The messages `viewer` sees right now, soonest end first.
    pub async fn showing_to(
        &self,
        viewer: &Viewer,
        now: i64,
    ) -> Result<Vec<Announcement>, AuthError> {
        let viewer = viewer.clone();
        let site = self.site;
        self.db
            .read(move |connection| {
                let mut found = read_all(connection, site, Some(now))?;
                found.retain(|announcement| may_see(&announcement.audience.visibility(), &viewer));
                found.sort_by_key(|announcement| (announcement.ends_at, announcement.id));
                Ok(found)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Whether any announcement is showing now, to anyone. A cheap check
    /// so most requests need nothing more.
    pub async fn any_showing(&self, now: i64) -> Result<bool, AuthError> {
        let site = self.site;
        self.db
            .read(move |connection| {
                connection
                    .query_row(
                        "SELECT 1 FROM announcements
                         WHERE ended_at IS NULL AND starts_at <= ?1 AND ends_at > ?1
                           AND hub_site_id = ?2 LIMIT 1",
                        (now, site),
                        |_| Ok(()),
                    )
                    .optional()
                    .map(|found| found.is_some())
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Ends one early. Gives its message, or `None` if there is no such
    /// announcement or it was over already.
    pub async fn end(&self, id: i64, now: i64) -> Result<Option<String>, AuthError> {
        let site = self.site;
        self.db
            .call(move |connection| {
                let message: Option<String> = connection
                    .query_row(
                        "SELECT message FROM announcements
                         WHERE id = ?1 AND ended_at IS NULL AND ends_at > ?2
                           AND hub_site_id = ?3",
                        (id, now, site),
                        |row| row.get(0),
                    )
                    .optional()?;
                if message.is_some() {
                    connection
                        .prepare("UPDATE announcements SET ended_at = ?2 WHERE id = ?1 AND hub_site_id = ?3")?
                        .execute((id, now, site))?;
                }
                Ok(message)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Deletes one. Gives its message, or `None` if there is no such one.
    pub async fn delete(&self, id: i64) -> Result<Option<String>, AuthError> {
        let site = self.site;
        self.db
            .call(move |connection| {
                let message: Option<String> = connection
                    .query_row(
                        "SELECT message FROM announcements WHERE id = ?1 AND hub_site_id = ?2",
                        (id, site),
                        |row| row.get(0),
                    )
                    .optional()?;
                connection
                    .prepare("DELETE FROM announcements WHERE id = ?1 AND hub_site_id = ?2")?
                    .execute((id, site))?;
                Ok(message)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Deletes what ended more than 30 days ago.
    pub async fn tidy(&self, now: i64) -> Result<(), AuthError> {
        self.db
            .call(move |connection| {
                connection
                    .prepare(
                        "DELETE FROM announcements
                         WHERE MIN(ends_at, COALESCE(ended_at, ends_at)) < ?1",
                    )?
                    .execute([now - KEEP_AFTER_END_DAYS * DAY])?;
                Ok(())
            })
            .await
            .map_err(AuthError::Db)
    }
}

/// Once an hour, deletes announcements that ended long ago, and
/// maintenance switches for websites and apps that are gone.
pub async fn keep_tidy(db: Db) {
    let announcements = Announcements::new(db.clone());
    let db_for_contact = db.clone();
    let maintenance = crate::maintenance::Maintenance::new(db);
    let mut every_hour = tokio::time::interval(std::time::Duration::from_secs(60 * 60));
    every_hour.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every_hour.tick().await;
        let now = jiff::Timestamp::now().as_second();
        if let Err(error) = announcements.tidy(now).await {
            eprintln!("Bottleship could not tidy its announcements: {error}");
        }
        let notifications = db_for_contact.clone();
        if let Err(error) = notifications
            .call(move |db| crate::notifications::tidy(db, now))
            .await
        {
            eprintln!("Bottleship could not tidy its notifications: {error}");
        }
        let counts = db_for_contact.clone();
        if let Err(error) = counts.call(move |db| crate::contact::tidy(db, now)).await {
            eprintln!("Bottleship could not tidy its contact form counts: {error}");
        }
        let activity = db_for_contact.clone();
        if let Err(error) = activity
            .call(move |db| crate::auth::tidy_activity(db, now))
            .await
        {
            eprintln!("Bottleship could not tidy its activity log: {error}");
        }
        if let Err(error) = tidy_reports(&db_for_contact, now).await {
            eprintln!("Bottleship could not tidy its old reports: {error}");
        }
        if let Err(error) = maintenance.tidy().await {
            eprintln!("Bottleship could not tidy its maintenance switches: {error}");
        }
    }
}

/// The announcements, with their groups. `showing_at`: only those showing
/// at that moment.
fn read_all(
    db: &Connection,
    site: HubSiteId,
    showing_at: Option<i64>,
) -> rusqlite::Result<Vec<Announcement>> {
    let rows = db
        .prepare(
            "SELECT id, message, kind, visibility, starts_at, ends_at, ended_at
             FROM announcements
             WHERE hub_site_id = ?2
               AND (?1 IS NULL OR (ended_at IS NULL AND starts_at <= ?1 AND ends_at > ?1))
             ORDER BY id DESC",
        )?
        .query_map((showing_at, site), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, Option<i64>>(6)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut found = Vec::with_capacity(rows.len());
    for (id, message, kind, visibility, starts_at, ends_at, ended_at) in rows {
        let audience = match visibility.as_str() {
            "everyone" => Audience::Everyone,
            "signed_in" => Audience::SignedIn,
            _ => Audience::Groups(
                db.prepare("SELECT group_id FROM announcement_groups WHERE announcement_id = ?1")?
                    .query_map([id], |row| row.get(0).map(GroupId::new))?
                    .collect::<rusqlite::Result<Vec<_>>>()?,
            ),
        };
        found.push(Announcement {
            id,
            message,
            // An unknown word (never written by Bottleship) is read as the plainer one.
            kind: Kind::from_key(&kind).unwrap_or(Kind::Information),
            audience,
            starts_at,
            ends_at,
            ended_at,
        });
    }
    Ok(found)
}

/// Deletes finished reports older than the time an admin chose (never, to start).
async fn tidy_reports(db: &Db, now: i64) -> Result<usize, crate::db::DbError> {
    db.call(move |db| crate::reports::inbox::tidy(db, now))
        .await
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn new(message: &str, end: Option<i64>) -> NewAnnouncement {
        NewAnnouncement {
            message: message.to_string(),
            kind: Kind::Information,
            audience: Audience::Everyone,
            starts_at: None,
            ends_at: end,
        }
    }

    #[test]
    fn messages_lose_control_and_invisible_characters() {
        assert_eq!(
            tidy_message("  Back \u{202e}at\n six\t\u{200b}pm \u{7} "),
            "Back at six pm"
        );
        assert_eq!(tidy_message("\u{feff}\u{2066}"), "");
        // Ordinary accented words are kept.
        assert_eq!(tidy_message("Fermé jusqu'à 18 h"), "Fermé jusqu'à 18 h");
    }

    #[test]
    fn good_announcements_pass_and_bad_ones_say_why() {
        let now = 1_000_000;
        assert!(check(&new("Hello", Some(now + 3600)), now).is_ok());
        assert_eq!(
            check(&new("   ", Some(now + 3600)), now),
            Err(vec![Refused::MessageMissing])
        );
        let long = "x".repeat(MAX_MESSAGE_CHARS + 1);
        assert_eq!(
            check(&new(&long, Some(now + 3600)), now),
            Err(vec![Refused::MessageTooLong])
        );
        assert!(check(&new(&"x".repeat(MAX_MESSAGE_CHARS), Some(now + 3600)), now).is_ok());
        assert_eq!(check(&new("Hi", None), now), Err(vec![Refused::EndMissing]));
        assert_eq!(
            check(&new("Hi", Some(now - 1)), now),
            Err(vec![Refused::EndInThePast])
        );
        assert_eq!(
            check(&new("Hi", Some(now + 91 * DAY)), now),
            Err(vec![Refused::EndTooFar])
        );
        assert!(check(&new("Hi", Some(now + 90 * DAY)), now).is_ok());
        let mut late = new("Hi", Some(now + 3600));
        late.starts_at = Some(now + 7200);
        assert_eq!(check(&late, now), Err(vec![Refused::EndBeforeStart]));
    }

    #[test]
    fn the_stage_follows_the_times_and_an_early_end() {
        let mut one = Announcement {
            id: 1,
            message: "x".into(),
            kind: Kind::Warning,
            audience: Audience::Everyone,
            starts_at: 100,
            ends_at: 200,
            ended_at: None,
        };
        assert_eq!(one.stage(50), Stage::Waiting);
        assert_eq!(one.stage(100), Stage::Showing);
        assert_eq!(one.stage(200), Stage::Over);
        one.ended_at = Some(150);
        assert_eq!(one.stage(160), Stage::Over);
    }
}
