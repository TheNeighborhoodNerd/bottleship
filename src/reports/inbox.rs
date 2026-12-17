//! The admins' inbox (#518 task 3): which reports show (open, mine,
//! waiting, done), a search, an order that puts what needs a person first,
//! and how long finished reports are kept.
//!
//! - Order: urgent, then New, then the newest answer (or the report's own
//!   time when nobody answered yet).
//! - Search covers the title, the text, the sender's name and the report's
//!   number (`12` or `#12`). It looks for the words as typed: `%` and `_`
//!   are ordinary letters.
//! - Finished reports are deleted after 90 days or a year if an admin
//!   chose that; never, to start. Open reports are never touched.

use rusqlite::{Connection, OptionalExtension, params};

use super::{COLUMNS, Report, listed_with};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// Everything not finished.
    Open,
    /// Not finished, and assigned to the one looking.
    Mine,
    /// Waiting for the member.
    Waiting,
    /// Done or declined.
    Done,
    All,
}

impl Show {
    pub const ALL: [Self; 5] = [Self::Open, Self::Mine, Self::Waiting, Self::Done, Self::All];

    pub fn key(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Mine => "mine",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::All => "all",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|show| show.key() == key)
            .unwrap_or(Self::Open)
    }

    /// The test a report must pass (`me` is a number, so it can be written in).
    fn condition(self, me: i64) -> String {
        match self {
            Self::Open => "reports.status NOT IN ('done', 'declined')".to_string(),
            Self::Mine => {
                format!("reports.status NOT IN ('done', 'declined') AND reports.assigned_to = {me}")
            }
            Self::Waiting => "reports.status = 'waiting'".to_string(),
            Self::Done => "reports.status IN ('done', 'declined')".to_string(),
            Self::All => "1 = 1".to_string(),
        }
    }
}

/// How many reports each list holds, for the tabs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub open: i64,
    pub mine: i64,
    pub waiting: i64,
    pub done: i64,
    pub all: i64,
}

impl Counts {
    pub fn of(&self, show: Show) -> i64 {
        match show {
            Show::Open => self.open,
            Show::Mine => self.mine,
            Show::Waiting => self.waiting,
            Show::Done => self.done,
            Show::All => self.all,
        }
    }
}

pub fn counts(db: &Connection, me: i64) -> rusqlite::Result<Counts> {
    let one = |show: Show| -> rusqlite::Result<i64> {
        db.query_row(
            &format!("SELECT COUNT(*) FROM reports WHERE {}", show.condition(me)),
            [],
            |row| row.get(0),
        )
    };
    Ok(Counts {
        open: one(Show::Open)?,
        mine: one(Show::Mine)?,
        waiting: one(Show::Waiting)?,
        done: one(Show::Done)?,
        all: one(Show::All)?,
    })
}

/// Reports not finished and assigned to `me`: the menu's count.
pub fn mine_count(db: &Connection, me: i64) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT COUNT(*) FROM reports
         WHERE assigned_to = ?1 AND status NOT IN ('done', 'declined')",
        [me],
        |row| row.get(0),
    )
}

/// The reports to list, in the inbox's order. `search` is looked for as
/// typed; at most 500 come back.
pub fn list(db: &Connection, show: Show, search: &str, me: i64) -> rusqlite::Result<Vec<Report>> {
    // ASCII only: SQLite's `lower()` folds A to Z alone, so folding more here
    // would make a typed "über" miss a title written "Über".
    let search = search.trim().to_ascii_lowercase();
    let wanted = search.trim_start_matches('#').to_string();
    let sql = format!(
        "SELECT {COLUMNS} WHERE ({condition})
           AND (:q = '' OR instr(lower(reports.title), :q) > 0
                        OR instr(lower(reports.body), :q) > 0
                        OR instr(lower(accounts.username), :q) > 0
                        OR CAST(reports.id AS TEXT) = :n)
         ORDER BY reports.urgent DESC,
                  reports.status = 'new' DESC,
                  reports.status IN ('done', 'declined'),
                  COALESCE((SELECT MAX(created_at) FROM report_replies
                            WHERE report_id = reports.id AND entry = 'reply'), reports.created_at) DESC,
                  reports.id DESC
         LIMIT 500",
        condition = show.condition(me),
    );
    listed_with(
        db,
        &sql,
        rusqlite::named_params! {":q": search, ":n": wanted},
        true,
    )
}

/// The address of one list, with a search kept (`q` is written as typed).
pub fn address(show: Show, search: &str) -> String {
    let mut link = format!("/admin/reports?show={}", show.key());
    if !search.is_empty() {
        link.push_str("&q=");
        link.push_str(&crate::web::form::percent_encode(search));
    }
    link
}

/// The page that asks before a report is deleted.
pub fn delete_ask_address(id: i64) -> String {
    format!("/admin/reports/delete-ask?id={id}")
}

/// How long finished reports are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepFor {
    Always,
    Days90,
    Year,
}

const KEEP_KEY: &str = "reports.delete_finished_after";

impl KeepFor {
    pub const ALL: [Self; 3] = [Self::Always, Self::Days90, Self::Year];

    pub fn key(self) -> &'static str {
        match self {
            Self::Always => "never",
            Self::Days90 => "90",
            Self::Year => "365",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|keep| keep.key() == key)
            .unwrap_or(Self::Always)
    }

    fn seconds(self) -> Option<i64> {
        match self {
            Self::Always => None,
            Self::Days90 => Some(90 * 24 * 60 * 60),
            Self::Year => Some(365 * 24 * 60 * 60),
        }
    }
}

pub fn keep_for(db: &Connection) -> rusqlite::Result<KeepFor> {
    let value: Option<String> = db
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [KEEP_KEY],
            |r| r.get(0),
        )
        .optional()?;
    Ok(value.as_deref().map_or(KeepFor::Always, KeepFor::from_key))
}

pub fn set_keep_for(db: &Connection, keep: KeepFor) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![KEEP_KEY, keep.key()],
    )?;
    Ok(())
}

/// The hourly tidy-up: deletes finished reports older than the chosen time
/// (counted from when they were finished). Gives how many went.
pub fn tidy(db: &Connection, now: i64) -> rusqlite::Result<usize> {
    let Some(seconds) = keep_for(db)?.seconds() else {
        return Ok(0);
    };
    db.execute(
        "DELETE FROM reports
         WHERE status IN ('done', 'declined') AND finished_at IS NOT NULL AND finished_at < ?1",
        [now - seconds],
    )
}

#[cfg(test)]
#[path = "inbox_tests.rs"]
mod tests;
