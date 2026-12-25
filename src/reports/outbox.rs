//! Reports by email (#518 task 4).
//!
//! - A message is queued inside the same transaction as the report or the
//!   answer ([`queue`]), with its readers decided then. If mail is down or
//!   not set up the report is still saved; [`due`] hands out what is waiting
//!   and [`failed`] moves it later (1, 5, 30, 120 minutes, then hourly) until
//!   a day has passed, when it is dropped and [`given_up`] counts it for the
//!   settings page.
//! - New and member answers go to admins with a confirmed address (to the
//!   admin the report is assigned to, once there is one). Answers and
//!   "finished" go to the member, only if they ticked it and their address is
//!   confirmed. A team note is never queued.
//! - Bottleship can't receive mail: every message has an Open report link.
//! - An admin whose address an email alert place for new reports already
//!   covers is skipped for New, so nobody gets it twice.

use rusqlite::{Connection, OptionalExtension, params};

const ADMINS_KEY: &str = "reports_email_admins";
const MEMBERS_KEY: &str = "reports_email_members";

/// How long a message is tried before it is dropped.
pub const GIVE_UP_AFTER: i64 = 24 * 60 * 60;

/// What a message is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    New,
    MemberAnswered,
    AdminAnswered,
    Finished,
}

impl What {
    pub fn key(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::MemberAnswered => "member_answered",
            Self::AdminAnswered => "admin_answered",
            Self::Finished => "finished",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [
            Self::New,
            Self::MemberAnswered,
            Self::AdminAnswered,
            Self::Finished,
        ]
        .into_iter()
        .find(|what| what.key() == key)
    }

    /// For a member (the report's sender) rather than the admins.
    pub fn for_member(self) -> bool {
        matches!(self, Self::AdminAnswered | Self::Finished)
    }
}

fn flag(db: &Connection, key: &str) -> rusqlite::Result<bool> {
    let value: Option<String> = db
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(value.as_deref() != Some("0"))
}

fn set_flag(db: &Connection, key: &str, on: bool) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![key, if on { "1" } else { "0" }],
    )?;
    Ok(())
}

/// Whether admins are emailed about new reports and answers (on by default).
pub fn email_admins(db: &Connection) -> rusqlite::Result<bool> {
    flag(db, ADMINS_KEY)
}

/// Whether members may choose email about their own reports (on by default).
pub fn members_may_choose(db: &Connection) -> rusqlite::Result<bool> {
    flag(db, MEMBERS_KEY)
}

pub fn save_settings(db: &Connection, admins: bool, members: bool) -> rusqlite::Result<()> {
    set_flag(db, ADMINS_KEY, admins)?;
    set_flag(db, MEMBERS_KEY, members)
}

/// Whether this member ticked email about their reports.
pub fn member_wants(db: &Connection, account: i64) -> rusqlite::Result<bool> {
    Ok(db
        .query_row(
            "SELECT wanted FROM report_member_email WHERE account_id = ?1",
            [account],
            |row| row.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(false))
}

pub fn set_member_wants(db: &Connection, account: i64, wanted: bool) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO report_member_email (account_id, wanted) VALUES (?1, ?2)
         ON CONFLICT (account_id) DO UPDATE SET wanted = excluded.wanted",
        params![account, wanted],
    )?;
    Ok(())
}

/// Whether this person has a confirmed email address.
pub fn has_address(db: &Connection, account: i64) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT email IS NOT NULL AND email_confirmed = 1 FROM accounts WHERE id = ?1",
        [account],
        |row| row.get(0),
    )
}

/// Where a member opens their report.
pub fn member_path(report: i64) -> String {
    format!("/reports/one?id={report}")
}

/// Queues `what` for report `report`, for whoever should hear it. Gives how
/// many messages were queued. Call inside the transaction that made the
/// change.
pub fn queue(db: &Connection, report: i64, what: What, now: i64) -> rusqlite::Result<usize> {
    let sender: Option<(i64, Option<i64>)> = db
        .query_row(
            "SELECT account_id, assigned_to FROM reports WHERE id = ?1",
            [report],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((sender, assigned)) = sender else {
        return Ok(0);
    };
    let readers: Vec<i64> = if what.for_member() {
        if members_may_choose(db)? && member_wants(db, sender)? {
            vec![sender]
        } else {
            Vec::new()
        }
    } else if !email_admins(db)? {
        Vec::new()
    } else if let (What::MemberAnswered, Some(admin)) = (what, assigned) {
        vec![admin]
    } else {
        // Every admin, but for New not one whose address an alert place for
        // new reports already writes to.
        db.prepare(
            "SELECT id FROM accounts
             WHERE role = 'admin' AND email IS NOT NULL AND email_confirmed = 1
               AND (?1 != 'new' OR NOT EXISTS (
                    SELECT 1 FROM alert_destinations
                    WHERE service = 'email' AND lower(shown) = lower(accounts.email)
                      AND (',' || kinds || ',') LIKE '%,report_new,%'))",
        )?
        .query_map([what.key()], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?
    };
    let mut queued = 0;
    // The sender doesn't get an email about their own new report or their own
    // answer (an admin can send reports too).
    for account in readers
        .into_iter()
        .filter(|account| what.for_member() || *account != sender)
    {
        db.execute(
            "INSERT INTO report_outbox (report_id, account_id, what, created_at, next_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![report, account, what.key(), now],
        )?;
        queued += 1;
    }
    Ok(queued)
}

/// One message ready to go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub id: i64,
    pub report: i64,
    pub what: What,
    /// A confirmed address, or the message is dropped quietly.
    pub to: String,
    pub for_member: bool,
    pub title: String,
    pub body: String,
    pub by: String,
    pub app: String,
    /// The newest answer's text, for answer messages.
    pub answer: String,
}

/// What is ready now (not more than `limit`).
pub fn due(db: &Connection, now: i64, limit: i64) -> rusqlite::Result<Vec<Due>> {
    let mut found = Vec::new();
    let mut statement = db.prepare(
        "SELECT o.id, o.report_id, o.what, a.email, r.title, r.body,
                (SELECT username FROM accounts WHERE id = r.account_id), r.app,
                COALESCE((SELECT body FROM report_replies
                          WHERE report_id = r.id AND entry = 'reply'
                          ORDER BY id DESC LIMIT 1), '')
         FROM report_outbox o
         JOIN reports r ON r.id = o.report_id
         JOIN accounts a ON a.id = o.account_id
         WHERE o.gave_up = 0 AND o.next_at <= ?1 AND a.email IS NOT NULL AND a.email_confirmed = 1
         ORDER BY o.id LIMIT ?2",
    )?;
    let rows = statement.query_map(params![now, limit], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, String>(7)?,
            row.get::<_, String>(8)?,
        ))
    })?;
    for row in rows {
        let (id, report, what, to, title, body, by, app, answer) = row?;
        if let Some(what) = What::from_key(&what) {
            found.push(Due {
                id,
                report,
                what,
                to,
                for_member: what.for_member(),
                title,
                body,
                by,
                app,
                answer,
            });
        }
    }
    // A message to an address that isn't confirmed (any more) can't be sent:
    // drop it rather than wait for ever.
    db.execute(
        "DELETE FROM report_outbox WHERE gave_up = 0 AND account_id IN
           (SELECT id FROM accounts WHERE email IS NULL OR email_confirmed != 1)",
        [],
    )?;
    Ok(found)
}

/// Sent: forget it.
pub fn sent(db: &Connection, id: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM report_outbox WHERE id = ?1", [id])?;
    Ok(())
}

/// When a message that has failed `tries` times is tried next.
pub fn wait_after(tries: i64) -> i64 {
    match tries {
        1 => 60,
        2 => 5 * 60,
        3 => 30 * 60,
        4 => 2 * 60 * 60,
        _ => 60 * 60,
    }
}

/// It failed: try later, or give up after a day.
pub fn failed(db: &Connection, id: i64, now: i64) -> rusqlite::Result<()> {
    let Some((tries, created)): Option<(i64, i64)> = db
        .query_row(
            "SELECT tries, created_at FROM report_outbox WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
    else {
        return Ok(());
    };
    let tries = tries + 1;
    if now - created >= GIVE_UP_AFTER {
        db.execute(
            "UPDATE report_outbox SET gave_up = 1, tries = ?2 WHERE id = ?1",
            params![id, tries],
        )?;
    } else {
        db.execute(
            "UPDATE report_outbox SET tries = ?2, next_at = ?3 WHERE id = ?1",
            params![id, tries, now + wait_after(tries)],
        )?;
    }
    Ok(())
}

/// How many emails were dropped after a day of failing.
pub fn given_up(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT COUNT(*) FROM report_outbox WHERE gave_up = 1",
        [],
        |row| row.get(0),
    )
}

/// Clears the "couldn't be sent" count once an admin has seen it.
pub fn forget_given_up(db: &Connection) -> rusqlite::Result<()> {
    db.execute("DELETE FROM report_outbox WHERE gave_up = 1", [])?;
    Ok(())
}

/// The subject and body of a message. `link` is the full address of the
/// report. A title with a line break can't add a header: the mail layer
/// makes the subject one line, and the body holds the text as it is.
pub fn text(due: &Due, link: &str) -> (String, String) {
    let subject = match due.what {
        What::New => format!("New report #{}: {}", due.report, due.title),
        What::MemberAnswered => format!("{} answered report #{}", due.by, due.report),
        What::AdminAnswered => format!("An answer to your report #{}", due.report),
        What::Finished => format!("Your report #{} is finished", due.report),
    };
    let mut body = String::new();
    match due.what {
        What::New => {
            body.push_str(&format!("{} sent a report", due.by));
            if !due.app.is_empty() {
                body.push_str(&format!(" about {}", due.app));
            }
            body.push_str(&format!(".\n\n{}\n\n{}\n", due.title, due.body));
        }
        What::MemberAnswered | What::AdminAnswered => {
            body.push_str(&format!("{}\n\n{}\n", due.title, due.answer));
        }
        What::Finished => body.push_str(&format!("{}\n", due.title)),
    }
    body.push_str(&format!("\nOpen report: {link}\n"));
    (subject, body)
}

#[cfg(test)]
#[path = "outbox_tests.rs"]
mod tests;
