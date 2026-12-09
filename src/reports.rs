//! Report to Admin (#468): anyone signed in tells the admins about a
//! problem or asks for something. Admins see every report under Settings,
//! Reports, reply, and mark it New, Seen or Done; the person who sent it
//! sees the replies and the status in their own Alerts and on their
//! account page.
//!
//! Nothing but what the person typed is kept, plus the page they were on
//! and Bottleship's version, both shown on the form before sending. A
//! person only ever reads their own reports; deleting an account deletes
//! its reports (the database's cascade).
//!
//! Report to Dev sends nothing from here: it is a link to the project's
//! public issue tracker ([`DEV_TRACKER`]).

use rusqlite::{Connection, OptionalExtension, params};

use crate::events::{self, EventKind};

/// Where Report to Dev goes: the project's public tracker on GitHub (#246).
pub const DEV_TRACKER: &str = "https://github.com/TheNeighborhoodNerd/bottleship/issues/new";

/// The most characters of a title, a description and a reply.
pub const MAX_TITLE: usize = 120;
pub const MAX_BODY: usize = 4_000;
pub const MAX_REPLY: usize = 2_000;
/// The most characters of the page a report was sent from.
pub const MAX_PAGE: usize = 300;
/// Reports one account may send in an hour.
pub const PER_HOUR: i64 = 5;
/// The server setting that says who sees Report to Dev.
pub const DEV_SETTING: &str = "report_to_dev";

/// A problem, or a request (for access, an app, a change).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Problem,
    Request,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Problem => "problem",
            Self::Request => "request",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "problem" => Some(Self::Problem),
            "request" => Some(Self::Request),
            _ => None,
        }
    }
}

/// Where a report stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    New,
    Seen,
    Done,
}

impl Status {
    pub const ALL: [Self; 3] = [Self::New, Self::Seen, Self::Done];

    pub fn key(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Seen => "seen",
            Self::Done => "done",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.key() == key)
    }
}

/// Who sees Report to Dev (Report to Admin is always there).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevShownTo {
    Everyone,
    Admins,
    Nobody,
}

impl DevShownTo {
    pub const ALL: [Self; 3] = [Self::Everyone, Self::Admins, Self::Nobody];

    pub fn key(self) -> &'static str {
        match self {
            Self::Everyone => "everyone",
            Self::Admins => "admins",
            Self::Nobody => "nobody",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shown| shown.key() == key)
    }

    /// Whether someone of this rank sees it.
    pub fn shows_to(self, admin: bool) -> bool {
        match self {
            Self::Everyone => true,
            Self::Admins => admin,
            Self::Nobody => false,
        }
    }
}

/// One reply, as both sides see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// The admin who wrote it, when their account is still there.
    pub by: Option<String>,
    pub body: String,
    pub created_at: i64,
}

/// One report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub id: i64,
    /// Who sent it (their username).
    pub by: String,
    pub kind: Kind,
    pub title: String,
    pub body: String,
    pub page: String,
    pub version: String,
    pub status: Status,
    pub created_at: i64,
    pub updated_at: i64,
    pub replies: Vec<Reply>,
}

/// What a person sends.
#[derive(Debug, Clone)]
pub struct New<'a> {
    pub kind: Kind,
    pub title: &'a str,
    pub body: &'a str,
    pub page: &'a str,
}

/// Why a report wasn't kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    NoTitle,
    TitleTooLong,
    BodyTooLong,
    /// [`PER_HOUR`] already this hour.
    TooMany,
}

/// The page a report came from, as kept: only a path on this server
/// (`/apps`), short, with no control characters. Its query and fragment are
/// dropped, so nothing typed into an address (a code, a search) is kept.
/// Anything else is empty.
pub fn tidy_page(page: &str) -> String {
    let page = page.trim();
    let page = page.split(['?', '#']).next().unwrap_or("");
    let fits = page.starts_with('/')
        && !page.starts_with("//")
        && page.chars().count() <= MAX_PAGE
        && !page.chars().any(|c| c.is_control() || c == '\\');
    if fits {
        page.to_string()
    } else {
        String::new()
    }
}

/// Keeps a report from `account`, and tells the admins (their Alerts, and
/// any alert place that takes reports), in one transaction. Returns its id.
pub fn create(
    db: &mut Connection,
    account: i64,
    new: &New<'_>,
    now: i64,
) -> rusqlite::Result<Result<i64, Refused>> {
    let title = new.title.trim();
    let body = new.body.trim();
    if title.is_empty() {
        return Ok(Err(Refused::NoTitle));
    }
    if title.chars().count() > MAX_TITLE {
        return Ok(Err(Refused::TitleTooLong));
    }
    if body.chars().count() > MAX_BODY {
        return Ok(Err(Refused::BodyTooLong));
    }
    let transaction = db.transaction()?;
    let lately: i64 = transaction.query_row(
        "SELECT COUNT(*) FROM reports WHERE account_id = ?1 AND created_at > ?2",
        params![account, now - 60 * 60],
        |row| row.get(0),
    )?;
    if lately >= PER_HOUR {
        return Ok(Err(Refused::TooMany));
    }
    let username: String = transaction.query_row(
        "SELECT username FROM accounts WHERE id = ?1",
        [account],
        |row| row.get(0),
    )?;
    transaction.execute(
        "INSERT INTO reports (account_id, kind, title, body, page, version, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'new', ?7, ?7)",
        params![
            account,
            new.kind.key(),
            title,
            body,
            tidy_page(new.page),
            crate::VERSION,
            now
        ],
    )?;
    let id = transaction.last_insert_rowid();
    let subject = format!("#{id} {}: {title} ({username})", new.kind.key());
    events::record(&transaction, EventKind::ReportNew, &subject, now)?;
    transaction.commit()?;
    Ok(Ok(id))
}

fn replies(db: &Connection, report: i64) -> rusqlite::Result<Vec<Reply>> {
    db.prepare(
        "SELECT accounts.username, report_replies.body, report_replies.created_at
         FROM report_replies LEFT JOIN accounts ON accounts.id = report_replies.account_id
         WHERE report_replies.report_id = ?1 ORDER BY report_replies.created_at, report_replies.id",
    )?
    .query_map([report], |row| {
        Ok(Reply {
            by: row.get(0)?,
            body: row.get(1)?,
            created_at: row.get(2)?,
        })
    })?
    .collect()
}

fn listed(
    db: &Connection,
    sql: &str,
    args: &[&dyn rusqlite::ToSql],
) -> rusqlite::Result<Vec<Report>> {
    let mut statement = db.prepare(sql)?;
    let rows = statement
        .query_map(args, |row| {
            let kind: String = row.get(2)?;
            let status: String = row.get(7)?;
            Ok(Report {
                id: row.get(0)?,
                by: row.get(1)?,
                kind: Kind::from_key(&kind).unwrap_or(Kind::Problem),
                title: row.get(3)?,
                body: row.get(4)?,
                page: row.get(5)?,
                version: row.get(6)?,
                status: Status::from_key(&status).unwrap_or(Status::New),
                created_at: row.get(8)?,
                updated_at: row.get(9)?,
                replies: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<Vec<Report>>>()?;
    rows.into_iter()
        .map(|mut report| {
            report.replies = replies(db, report.id)?;
            Ok(report)
        })
        .collect()
}

const COLUMNS: &str = "reports.id, accounts.username, reports.kind, reports.title, reports.body,
    reports.page, reports.version, reports.status, reports.created_at, reports.updated_at
    FROM reports JOIN accounts ON accounts.id = reports.account_id";

/// This person's own reports, newest first.
pub fn own(db: &Connection, account: i64) -> rusqlite::Result<Vec<Report>> {
    listed(
        db,
        &format!("SELECT {COLUMNS} WHERE reports.account_id = ?1 ORDER BY reports.id DESC"),
        &[&account],
    )
}

/// Every report, for admins: those not done first, then newest first.
pub fn all(db: &Connection) -> rusqlite::Result<Vec<Report>> {
    listed(
        db,
        &format!("SELECT {COLUMNS} ORDER BY reports.status = 'done', reports.id DESC LIMIT 500"),
        &[],
    )
}

/// How many reports are New, for the Settings page.
pub fn new_count(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT COUNT(*) FROM reports WHERE status = 'new'",
        [],
        |row| row.get(0),
    )
}

/// The reporter and title of report `id`, if it exists.
fn reporter(db: &Connection, id: i64) -> rusqlite::Result<Option<(i64, String)>> {
    db.query_row(
        "SELECT account_id, title FROM reports WHERE id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// What the reporter's Alerts says: the report's title and what happened.
fn tell_reporter(
    db: &Connection,
    account: i64,
    title: &str,
    happened: &str,
    body: &str,
    now: i64,
) -> rusqlite::Result<()> {
    let heading: String = [happened, title]
        .concat()
        .chars()
        .take(crate::notifications::MAX_TITLE)
        .collect();
    crate::notifications::add(
        db,
        account,
        crate::notifications::REPORT,
        &heading,
        body,
        now,
    )
}

/// An admin's reply to report `id`: kept, the report marked Seen if it was
/// New, and the reporter told in their Alerts. `false` when there is no
/// such report or the reply is empty or too long.
pub fn reply(
    db: &mut Connection,
    id: i64,
    admin: i64,
    body: &str,
    words: (&str, &str),
    now: i64,
) -> rusqlite::Result<bool> {
    let body = body.trim();
    if body.is_empty() || body.chars().count() > MAX_REPLY {
        return Ok(false);
    }
    let transaction = db.transaction()?;
    let Some((account, title)) = reporter(&transaction, id)? else {
        return Ok(false);
    };
    transaction.execute(
        "INSERT INTO report_replies (report_id, account_id, body, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![id, admin, body, now],
    )?;
    transaction.execute(
        "UPDATE reports SET status = CASE status WHEN 'new' THEN 'seen' ELSE status END, updated_at = ?2
         WHERE id = ?1",
        params![id, now],
    )?;
    let (replied, _) = words;
    tell_reporter(&transaction, account, &title, replied, body, now)?;
    transaction.commit()?;
    Ok(true)
}

/// Marks report `id` New, Seen or Done. The reporter is told when it is
/// Done. `false` when there is no such report.
pub fn set_status(
    db: &mut Connection,
    id: i64,
    status: Status,
    words: (&str, &str),
    now: i64,
) -> rusqlite::Result<bool> {
    let transaction = db.transaction()?;
    let Some((account, title)) = reporter(&transaction, id)? else {
        return Ok(false);
    };
    let changed = transaction.execute(
        "UPDATE reports SET status = ?2, updated_at = ?3 WHERE id = ?1 AND status != ?2",
        params![id, status.key(), now],
    )?;
    if changed > 0 && status == Status::Done {
        let (_, done) = words;
        tell_reporter(&transaction, account, &title, done, "", now)?;
    }
    transaction.commit()?;
    Ok(true)
}

/// Deletes report `id` and its replies.
pub fn delete(db: &Connection, id: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM reports WHERE id = ?1", [id])?;
    Ok(())
}

/// Who sees Report to Dev: everyone unless an admin chose otherwise.
pub fn dev_shown_to(db: &Connection) -> rusqlite::Result<DevShownTo> {
    let value: Option<String> = db
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [DEV_SETTING],
            |row| row.get(0),
        )
        .optional()?;
    Ok(value
        .as_deref()
        .and_then(DevShownTo::from_key)
        .unwrap_or(DevShownTo::Everyone))
}

pub fn set_dev_shown_to(db: &Connection, shown: DevShownTo) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![DEV_SETTING, shown.key()],
    )?;
    Ok(())
}

/// The Report to Dev address: the tracker's new-issue form with only
/// Bottleship's version filled in. Nothing about the person or this server.
pub fn dev_link() -> String {
    let body = ["Bottleship version: ", crate::VERSION, "\n\n"].concat();
    [
        DEV_TRACKER,
        "?body=",
        &crate::web::form::percent_encode(&body),
    ]
    .concat()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_a_short_path_on_this_server_is_kept_as_the_page() {
        assert_eq!(tidy_page("/apps?code=123456#top"), "/apps");
        assert_eq!(tidy_page(" /admin "), "/admin");
        for odd in [
            "https://example.com/",
            "//example.com",
            "apps",
            "/a\nb",
            "/a\\b",
        ] {
            assert_eq!(tidy_page(odd), "", "{odd:?}");
        }
        assert_eq!(tidy_page(&["/", &"a".repeat(MAX_PAGE)].concat()), "");
    }

    #[test]
    fn the_public_places_are_on_github() {
        assert_eq!(
            DEV_TRACKER,
            "https://github.com/TheNeighborhoodNerd/bottleship/issues/new"
        );
        assert_eq!(
            crate::updates::DEFAULT_ADDRESS,
            "https://api.github.com/repos/TheNeighborhoodNerd/bottleship/releases/latest"
        );
    }

    #[test]
    fn the_dev_link_carries_only_the_version() {
        let link = dev_link();
        assert!(link.starts_with(DEV_TRACKER));
        assert!(link.contains(&crate::web::form::percent_encode(crate::VERSION)));
        assert_eq!(link.matches('?').count(), 1);
        assert_eq!(link.matches('=').count(), 1);
    }

    #[test]
    fn keys_read_back() {
        for status in Status::ALL {
            assert_eq!(Status::from_key(status.key()), Some(status));
        }
        for shown in DevShownTo::ALL {
            assert_eq!(DevShownTo::from_key(shown.key()), Some(shown));
        }
        assert_eq!(Kind::from_key("request"), Some(Kind::Request));
        assert!(Kind::from_key("other").is_none());
        assert!(DevShownTo::Admins.shows_to(true) && !DevShownTo::Admins.shows_to(false));
        assert!(!DevShownTo::Nobody.shows_to(true));
    }
}
