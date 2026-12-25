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

pub mod forge;
pub mod images;
pub mod inbox;
pub mod outbox;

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
    Question,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Problem => "problem",
            Self::Request => "request",
            Self::Question => "question",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "problem" => Some(Self::Problem),
            "request" => Some(Self::Request),
            "question" => Some(Self::Question),
            _ => None,
        }
    }
}

/// Where a report stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    New,
    /// Someone is on it.
    Open,
    /// Waiting for the member's answer.
    Waiting,
    Done,
    /// Won't be done, and said so.
    Declined,
}

impl Status {
    pub const ALL: [Self; 5] = [
        Self::New,
        Self::Open,
        Self::Waiting,
        Self::Done,
        Self::Declined,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Open => "open",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Declined => "declined",
        }
    }

    /// Done or declined: nothing more to do.
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Declined)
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
    /// Written by the member who sent the report.
    pub from_member: bool,
    /// The team's own note: never shown to a member.
    pub note: bool,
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
    /// The app it is about, as the member chose it.
    pub app: String,
    /// The admin handling it (their username).
    pub assigned_to: Option<String>,
    pub urgent: bool,
    pub finished_at: Option<i64>,
}

/// What a person sends.
#[derive(Debug, Clone)]
pub struct New<'a> {
    pub kind: Kind,
    pub title: &'a str,
    pub body: &'a str,
    pub page: &'a str,
    /// The app it is about, as chosen; empty for something else.
    pub app: &'a str,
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
        "INSERT INTO reports (account_id, kind, title, body, page, version, app, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?8, 'new', ?7, ?7)",
        params![
            account,
            new.kind.key(),
            title,
            body,
            tidy_page(new.page),
            crate::VERSION,
            now,
            new.app.chars().take(120).collect::<String>()
        ],
    )?;
    let id = transaction.last_insert_rowid();
    let subject = format!("#{id} {}: {title} ({username})", new.kind.key());
    events::record(&transaction, EventKind::ReportNew, &subject, now)?;
    outbox::queue(&transaction, id, outbox::What::New, now)?;
    transaction.commit()?;
    Ok(Ok(id))
}

/// A report's entries. `with_notes` is for admins only: a member never gets
/// a team note, whatever asks.
fn replies(db: &Connection, report: i64, with_notes: bool) -> rusqlite::Result<Vec<Reply>> {
    db.prepare(
        "SELECT accounts.username, report_replies.body, report_replies.created_at,
                report_replies.side = 'member', report_replies.entry = 'note'
         FROM report_replies LEFT JOIN accounts ON accounts.id = report_replies.account_id
         WHERE report_replies.report_id = ?1 AND (?2 OR report_replies.entry = 'reply')
         ORDER BY report_replies.created_at, report_replies.id",
    )?
    .query_map(params![report, with_notes], |row| {
        Ok(Reply {
            by: row.get(0)?,
            body: row.get(1)?,
            created_at: row.get(2)?,
            from_member: row.get(3)?,
            note: row.get(4)?,
        })
    })?
    .collect()
}

fn listed(
    db: &Connection,
    sql: &str,
    args: &[&dyn rusqlite::ToSql],
    with_notes: bool,
) -> rusqlite::Result<Vec<Report>> {
    listed_with(
        db,
        sql,
        rusqlite::params_from_iter(args.iter().copied()),
        with_notes,
    )
}

fn listed_with<P: rusqlite::Params>(
    db: &Connection,
    sql: &str,
    args: P,
    with_notes: bool,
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
                app: row.get(10)?,
                assigned_to: row.get(11)?,
                urgent: row.get(12)?,
                finished_at: row.get(13)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<Report>>>()?;
    rows.into_iter()
        .map(|mut report| {
            report.replies = replies(db, report.id, with_notes)?;
            Ok(report)
        })
        .collect()
}

pub(crate) const COLUMNS: &str =
    "reports.id, accounts.username, reports.kind, reports.title, reports.body,
    reports.page, reports.version, reports.status, reports.created_at, reports.updated_at,
    reports.app, (SELECT username FROM accounts WHERE id = reports.assigned_to),
    reports.urgent, reports.finished_at
    FROM reports JOIN accounts ON accounts.id = reports.account_id";

/// This person's own reports, newest first.
pub fn own(db: &Connection, account: i64) -> rusqlite::Result<Vec<Report>> {
    listed(
        db,
        &format!("SELECT {COLUMNS} WHERE reports.account_id = ?1 ORDER BY reports.id DESC"),
        &[&account],
        false,
    )
}

/// Every report, for admins: those not done first, then newest first.
pub fn all(db: &Connection) -> rusqlite::Result<Vec<Report>> {
    listed(
        db,
        &format!(
            "SELECT {COLUMNS} ORDER BY reports.status IN ('done', 'declined'), reports.urgent DESC, reports.id DESC LIMIT 500"
        ),
        &[],
        true,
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
        "UPDATE reports SET status = CASE status WHEN 'new' THEN 'open' ELSE status END, updated_at = ?2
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
        "UPDATE reports SET status = ?2, updated_at = ?3,
             finished_at = CASE WHEN ?2 IN ('done', 'declined') THEN ?3 END
         WHERE id = ?1 AND status != ?2",
        params![id, status.key(), now],
    )?;
    if changed > 0 && status == Status::Done {
        let (_, done) = words;
        tell_reporter(&transaction, account, &title, done, "", now)?;
    }
    if changed > 0 && status.is_finished() {
        outbox::queue(&transaction, id, outbox::What::Finished, now)?;
    }
    transaction.commit()?;
    Ok(true)
}

/// Deletes report `id` and its replies.
pub fn delete(db: &Connection, id: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM reports WHERE id = ?1", [id])?;
    Ok(())
}

/// Who is looking at a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Viewer {
    /// A member: only their own reports, never a team note.
    Member(i64),
    Admin(i64),
}

/// What is added to a report's thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Reply,
    /// The team's own note; only an admin may write one.
    Note,
}

/// Why an entry wasn't added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryRefused {
    /// No such report, or not this member's (the same answer for both).
    NotFound,
    Empty,
    TooLong,
    /// A member may write [`REPLIES_PER_HOUR`] an hour.
    TooMany,
    /// Only an admin may write a note.
    NotAllowed,
}

/// Replies one member may send in an hour.
pub const REPLIES_PER_HOUR: i64 = 20;

/// One report as `viewer` may read it: `None` when it doesn't exist or isn't
/// the member's own. A member's copy has no team notes.
pub fn one(db: &Connection, id: i64, viewer: Viewer) -> rusqlite::Result<Option<Report>> {
    let (sql, notes, args): (String, bool, Vec<i64>) = match viewer {
        Viewer::Member(account) => (
            format!("SELECT {COLUMNS} WHERE reports.id = ?1 AND reports.account_id = ?2"),
            false,
            vec![id, account],
        ),
        Viewer::Admin(_) => (
            format!("SELECT {COLUMNS} WHERE reports.id = ?1"),
            true,
            vec![id],
        ),
    };
    let args: Vec<&dyn rusqlite::ToSql> = args.iter().map(|a| a as &dyn rusqlite::ToSql).collect();
    Ok(listed(db, &sql, &args, notes)?.into_iter().next())
}

/// Adds a reply or a note to report `id`.
///
/// - A member's reply opens a waiting, done or declined report again, and
///   counts against their hourly limit.
/// - An admin's reply moves New to Open, or to Waiting when `needs_answer`;
///   the member is told in their Alerts, with a link to the report.
/// - A note changes nothing and tells nobody.
#[allow(clippy::too_many_arguments)]
pub fn add_entry(
    db: &mut Connection,
    id: i64,
    viewer: Viewer,
    kind: EntryKind,
    body: &str,
    needs_answer: bool,
    replied_words: &str,
    now: i64,
) -> rusqlite::Result<Result<(), EntryRefused>> {
    let body = body.trim();
    if body.is_empty() {
        return Ok(Err(EntryRefused::Empty));
    }
    if body.chars().count() > MAX_REPLY {
        return Ok(Err(EntryRefused::TooLong));
    }
    let transaction = db.transaction()?;
    let Some((owner, title)) = reporter(&transaction, id)? else {
        return Ok(Err(EntryRefused::NotFound));
    };
    let (who, side) = match viewer {
        Viewer::Member(account) => {
            if account != owner {
                return Ok(Err(EntryRefused::NotFound));
            }
            if kind == EntryKind::Note {
                return Ok(Err(EntryRefused::NotAllowed));
            }
            let lately: i64 = transaction.query_row(
                "SELECT COUNT(*) FROM report_replies
                 WHERE account_id = ?1 AND side = 'member' AND created_at > ?2",
                params![account, now - 60 * 60],
                |row| row.get(0),
            )?;
            if lately >= REPLIES_PER_HOUR {
                return Ok(Err(EntryRefused::TooMany));
            }
            (account, "member")
        }
        Viewer::Admin(account) => (account, "admin"),
    };
    let entry = match kind {
        EntryKind::Reply => "reply",
        EntryKind::Note => "note",
    };
    transaction.execute(
        "INSERT INTO report_replies (report_id, account_id, entry, side, body, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, who, entry, side, body, now],
    )?;
    if kind == EntryKind::Reply {
        let status = match viewer {
            Viewer::Member(_) => {
                "CASE WHEN status IN ('waiting', 'done', 'declined') THEN 'open' ELSE status END"
            }
            Viewer::Admin(_) => {
                if needs_answer {
                    "'waiting'"
                } else {
                    "CASE status WHEN 'new' THEN 'open' ELSE status END"
                }
            }
        };
        // A reopened report is no longer finished.
        transaction.execute(
            &format!(
                "UPDATE reports SET status = {status}, updated_at = ?2,
                   finished_at = CASE WHEN {status} IN ('done', 'declined') THEN finished_at END
                 WHERE id = ?1"
            ),
            params![id, now],
        )?;
        if matches!(viewer, Viewer::Admin(_)) {
            tell_reporter(&transaction, owner, &title, replied_words, body, now)?;
            link_latest_alert(&transaction, owner, id)?;
            outbox::queue(&transaction, id, outbox::What::AdminAnswered, now)?;
        } else {
            outbox::queue(&transaction, id, outbox::What::MemberAnswered, now)?;
        }
    }
    transaction.commit()?;
    Ok(Ok(()))
}

/// Points the member's newest alert at their report.
fn link_latest_alert(db: &Connection, account: i64, report: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE notifications SET link = ?3
         WHERE id = (SELECT MAX(id) FROM notifications WHERE account_id = ?1 AND kind = ?2)",
        params![
            account,
            crate::notifications::REPORT,
            format!("/reports/one?id={report}")
        ],
    )?;
    Ok(())
}

/// Hands a report to an admin, or to nobody. Never to a member: `false` when
/// `to` isn't an admin's account (or there is no such report).
pub fn assign(db: &Connection, id: i64, to: Option<i64>, now: i64) -> rusqlite::Result<bool> {
    if let Some(account) = to {
        let admin: bool = db
            .query_row(
                "SELECT role = 'admin' FROM accounts WHERE id = ?1",
                [account],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(false);
        if !admin {
            return Ok(false);
        }
    }
    let changed = db.execute(
        "UPDATE reports SET assigned_to = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, to, now],
    )?;
    Ok(changed > 0)
}

/// The admins' accounts, to hand reports to: id and name.
pub fn admins(db: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare("SELECT id, username FROM accounts WHERE role = 'admin' ORDER BY username_key")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// Marks a report urgent, or not. `false` when there is no such report.
pub fn set_urgent(db: &Connection, id: i64, urgent: bool) -> rusqlite::Result<bool> {
    Ok(db.execute(
        "UPDATE reports SET urgent = ?2 WHERE id = ?1",
        params![id, urgent],
    )? > 0)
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

    fn database() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at) VALUES
                 (1, 'Sam', 'sam', 'x', 'admin', 0),
                 (2, 'Robin', 'robin', 'x', 'member', 0),
                 (3, 'Casey', 'casey', 'x', 'member', 0);",
        )
        .unwrap();
        db
    }

    fn sent(db: &mut Connection, by: i64, now: i64) -> i64 {
        create(
            db,
            by,
            &New {
                kind: Kind::Problem,
                title: "Plex",
                body: "spins",
                page: "/",
                app: "",
            },
            now,
        )
        .unwrap()
        .unwrap()
    }

    fn status(db: &Connection, id: i64) -> String {
        db.query_row("SELECT status FROM reports WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .unwrap()
    }

    #[test]
    fn a_member_reads_and_answers_only_their_own_and_never_gets_a_note() {
        let mut db = database();
        let id = sent(&mut db, 2, 100);
        // Casey gets the same answer as for a report that doesn't exist.
        assert!(one(&db, id, Viewer::Member(3)).unwrap().is_none());
        assert!(one(&db, 999, Viewer::Member(2)).unwrap().is_none());
        assert_eq!(
            add_entry(
                &mut db,
                id,
                Viewer::Member(3),
                EntryKind::Reply,
                "hi",
                false,
                "",
                101
            )
            .unwrap(),
            Err(EntryRefused::NotFound)
        );
        // An admin's note and reply: the member sees only the reply.
        add_entry(
            &mut db,
            id,
            Viewer::Admin(1),
            EntryKind::Note,
            "secret plan",
            false,
            "",
            102,
        )
        .unwrap()
        .unwrap();
        add_entry(
            &mut db,
            id,
            Viewer::Admin(1),
            EntryKind::Reply,
            "restart it",
            false,
            "Reply: ",
            103,
        )
        .unwrap()
        .unwrap();
        let mine = one(&db, id, Viewer::Member(2)).unwrap().unwrap();
        assert_eq!(mine.replies.len(), 1);
        assert_eq!(mine.replies[0].body, "restart it");
        assert!(own(&db, 2).unwrap()[0].replies.iter().all(|r| !r.note));
        let theirs = one(&db, id, Viewer::Admin(1)).unwrap().unwrap();
        assert_eq!(theirs.replies.len(), 2);
        // A member can't write a note.
        assert_eq!(
            add_entry(
                &mut db,
                id,
                Viewer::Member(2),
                EntryKind::Note,
                "x",
                false,
                "",
                104
            )
            .unwrap(),
            Err(EntryRefused::NotAllowed)
        );
    }

    #[test]
    fn replies_move_the_status_the_way_the_plan_says() {
        let mut db = database();
        let id = sent(&mut db, 2, 100);
        let admin = |db: &mut Connection, ask: bool, at: i64| {
            add_entry(
                db,
                id,
                Viewer::Admin(1),
                EntryKind::Reply,
                "ok",
                ask,
                "",
                at,
            )
            .unwrap()
            .unwrap();
        };
        // A note changes nothing.
        add_entry(
            &mut db,
            id,
            Viewer::Admin(1),
            EntryKind::Note,
            "hm",
            false,
            "",
            101,
        )
        .unwrap()
        .unwrap();
        assert_eq!(status(&db, id), "new");
        admin(&mut db, false, 102);
        assert_eq!(status(&db, id), "open");
        admin(&mut db, true, 103);
        assert_eq!(status(&db, id), "waiting");
        add_entry(
            &mut db,
            id,
            Viewer::Member(2),
            EntryKind::Reply,
            "all of them",
            false,
            "",
            104,
        )
        .unwrap()
        .unwrap();
        assert_eq!(status(&db, id), "open");
        // Done, then the member answers: open again, and no longer finished.
        set_status(&mut db, id, Status::Done, ("", ""), 105).unwrap();
        let finished: Option<i64> = db
            .query_row("SELECT finished_at FROM reports WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(finished, Some(105));
        add_entry(
            &mut db,
            id,
            Viewer::Member(2),
            EntryKind::Reply,
            "again",
            false,
            "",
            106,
        )
        .unwrap()
        .unwrap();
        assert_eq!(status(&db, id), "open");
        let finished: Option<i64> = db
            .query_row("SELECT finished_at FROM reports WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(finished, None);
    }

    #[test]
    fn the_21st_member_reply_in_an_hour_is_refused_but_the_next_hour_is_fine() {
        let mut db = database();
        let id = sent(&mut db, 2, 100);
        for n in 0..REPLIES_PER_HOUR {
            add_entry(
                &mut db,
                id,
                Viewer::Member(2),
                EntryKind::Reply,
                "x",
                false,
                "",
                200 + n,
            )
            .unwrap()
            .unwrap();
        }
        assert_eq!(
            add_entry(
                &mut db,
                id,
                Viewer::Member(2),
                EntryKind::Reply,
                "x",
                false,
                "",
                300
            )
            .unwrap(),
            Err(EntryRefused::TooMany)
        );
        add_entry(
            &mut db,
            id,
            Viewer::Member(2),
            EntryKind::Reply,
            "x",
            false,
            "",
            200 + 3_700,
        )
        .unwrap()
        .unwrap();
        // Admins aren't limited by it.
        add_entry(
            &mut db,
            id,
            Viewer::Admin(1),
            EntryKind::Reply,
            "x",
            false,
            "",
            301,
        )
        .unwrap()
        .unwrap();
    }

    #[test]
    fn a_report_goes_to_an_admin_never_to_a_member_and_an_empty_or_long_entry_is_refused() {
        let mut db = database();
        let id = sent(&mut db, 2, 100);
        assert!(assign(&db, id, Some(1), 101).unwrap());
        assert_eq!(
            one(&db, id, Viewer::Admin(1))
                .unwrap()
                .unwrap()
                .assigned_to
                .as_deref(),
            Some("Sam")
        );
        assert!(
            !assign(&db, id, Some(3), 102).unwrap(),
            "a member can't be given a report"
        );
        assert!(assign(&db, id, None, 103).unwrap());
        assert!(set_urgent(&db, id, true).unwrap());
        assert!(one(&db, id, Viewer::Admin(1)).unwrap().unwrap().urgent);
        for (body, expected) in [
            ("  ", EntryRefused::Empty),
            (&"x".repeat(MAX_REPLY + 1), EntryRefused::TooLong),
        ] {
            assert_eq!(
                add_entry(
                    &mut db,
                    id,
                    Viewer::Admin(1),
                    EntryKind::Reply,
                    body,
                    false,
                    "",
                    104
                )
                .unwrap(),
                Err(expected)
            );
        }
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
