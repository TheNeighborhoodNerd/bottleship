//! Each person's own notifications (#323): alerts for admins (a copy of what
//! Bottleship tells its alert places, kept whether or not any are set up),
//! and "your access ends" for members. Plain text, newest first, kept to the
//! newest 200 each.
//!
//! The SQL lives here, not in the page, which only shows what this module
//! hands it. Every read and write is for one account, taken from the
//! session: nobody sees or changes another person's rows.

use rusqlite::{Connection, params};

use crate::alerts;
use crate::events::{Event, EventKind};
use crate::web::text::{Language, Text};

pub mod timeline;

/// What a person keeps: the newest of these.
pub const KEEP: i64 = 200;
/// Read ones older than this many days are removed by the hourly tidy-up.
pub const READ_KEEP_DAYS: i64 = 90;
/// A page of the list.
pub const PER_PAGE: i64 = 20;
/// The most characters of a title and of a body.
pub const MAX_TITLE: usize = 200;
pub const MAX_BODY: usize = 2_000;
/// The kind of the "your access ends" notice (alerts use their event's key).
pub const ACCESS_ENDS: &str = "access_ends";
/// The kind of "New sign-in to your account": only ever the person's own.
pub const OWN_SIGN_IN: &str = "own_sign_in";
/// The kind of "an admin replied to your report" and "your report is done"
/// (#468): the reporter's own, whatever their rank.
pub const REPORT: &str = "report";
/// The repeat key's prefix: the inbox judges repeats on its own rows in
/// `alerts_sent`, so it never uses up or silences an alert place.
const REPEAT_PREFIX: &str = "inbox:";
/// The kind the inbox counts an app's alerts under (at most
/// [`alerts::monitors::PER_MONITOR_HOUR`] an hour for each address).
const APP_COUNT: &str = "inbox-app";

/// One notification, as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub created_at: i64,
    pub unread: bool,
    /// A page on this server the alert is about (an app, a host, a report),
    /// or empty.
    pub link: String,
    /// Quiet hours kept it from the places alerts are sent.
    pub held: bool,
}

impl Notification {
    /// What it is about, as it was told (empty when it doesn't say), and its
    /// message without that.
    pub fn parts(&self) -> (String, String) {
        let (message, subject) = timeline::split(&self.body);
        (subject, message)
    }

    /// The app, host or job it is about, or empty.
    pub fn name(&self) -> String {
        timeline::name_of(EventKind::from_key(&self.kind), &self.parts().0)
    }
}

/// The page an alert opens: its own `link`, else that of the app or host it
/// is about (`thing`, [`crate::events::record_about`]) while there is one.
fn opens(db: &Connection, link: &str, kind: &str, thing: Option<&str>) -> rusqlite::Result<String> {
    let page = |sql: &str, id: &str, address: &str| -> rusqlite::Result<String> {
        let there: bool = db.prepare(sql)?.query_row([id], |row| row.get(0))?;
        Ok(if there {
            [address, &crate::web::form::percent_encode(id)].concat()
        } else {
            String::new()
        })
    };
    let Some(thing) = thing.filter(|_| link.is_empty()) else {
        return Ok(link.to_string());
    };
    // "An app is slow" keeps the app's address as it is.
    let app = thing
        .strip_prefix(crate::events::APP)
        .or((kind == EventKind::AppSlow.key()).then_some(thing));
    if let Some(address) = app {
        return page(
            "SELECT EXISTS (SELECT 1 FROM monitors WHERE address = ?1)",
            address,
            &[crate::web::pages::common::ADMIN_MONITOR_ITEM, "?address="].concat(),
        );
    }
    if let Some(host) = thing.strip_prefix(crate::events::HOST) {
        return page(
            "SELECT EXISTS (SELECT 1 FROM machines WHERE id = ?1)",
            host.split('/').next().unwrap_or(host),
            &[crate::web::pages::common::MACHINES_ONE, "?id="].concat(),
        );
    }
    Ok(String::new())
}

fn capped(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// Adds one notification for `account` and trims them to [`KEEP`]: unread
/// ones first, then the newest (so a flood of alerts pushes out read ones
/// before an unread one), together (a savepoint, so it works inside a transaction too).
pub fn add(
    db: &Connection,
    account: i64,
    kind: &str,
    title: &str,
    body: &str,
    now: i64,
) -> rusqlite::Result<()> {
    db.execute_batch("SAVEPOINT notification_add")?;
    let done = (|| {
        db.execute(
            "INSERT INTO notifications (account_id, kind, title, body, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                account,
                capped(kind, 40),
                capped(title, MAX_TITLE),
                capped(body, MAX_BODY),
                now
            ],
        )?;
        db.execute(
            "DELETE FROM notifications
              WHERE account_id = ?1
                AND id NOT IN (SELECT id FROM notifications WHERE account_id = ?1
                               ORDER BY read_at IS NULL DESC, id DESC LIMIT ?2)",
            params![account, KEEP],
        )?;
        Ok(())
    })();
    match done {
        Ok(()) => db.execute_batch("RELEASE notification_add"),
        Err(error) => {
            let _ = db.execute_batch("ROLLBACK TO notification_add; RELEASE notification_add");
            Err(error)
        }
    }
}

/// The admins an event is for. A Co-Admin's action on the Admin's things
/// goes to the Admin only; an admin's sign-in from somewhere new to the
/// Admin and that admin (found by the name the subject starts with); every
/// other alert to every admin.
fn recipients(db: &Connection, event: &Event) -> rusqlite::Result<Vec<i64>> {
    let sql = match event.kind {
        EventKind::CoAdminAction => "SELECT id FROM accounts WHERE role = 'admin' AND owner = 1",
        EventKind::AdminSignIn => {
            "SELECT id FROM accounts WHERE role = 'admin'
               AND (owner = 1 OR substr(?1, 1, length(username) + 6) = username || ' from ')"
        }
        _ => "SELECT id FROM accounts WHERE role = 'admin'",
    };
    let mut statement = db.prepare(sql)?;
    if event.kind == EventKind::AdminSignIn {
        statement
            .query_map([&event.subject], |row| row.get(0))?
            .collect()
    } else {
        statement.query_map([], |row| row.get(0))?.collect()
    }
}

/// Writes the admins' copy of an alert, whether or not any place takes it.
/// Judged by its own repeat key (`inbox:<kind>` rows in `alerts_sent`, never
/// released, so a failed send can't double it) and, for an app, its own count
/// (never `monitors::take_hour`, which drives the places' catch-up).
pub fn note_alert(db: &Connection, event: &Event, now: i64) -> rusqlite::Result<()> {
    note_alert_as(db, event, false, now).map(|_| ())
}

/// [`note_alert`], marked when quiet hours hold it back (`held`). Whether it
/// was written: a repeat isn't.
pub(crate) fn note_alert_as(
    db: &Connection,
    event: &Event,
    held: bool,
    now: i64,
) -> rusqlite::Result<bool> {
    // All or nothing: the repeat key is only used when every admin got it.
    db.execute_batch("SAVEPOINT notification_alert")?;
    match note_alert_inner(db, event, held, now) {
        Ok(written) => {
            db.execute_batch("RELEASE notification_alert")?;
            Ok(written)
        }
        Err(error) => {
            let _ = db.execute_batch("ROLLBACK TO notification_alert; RELEASE notification_alert");
            Err(error)
        }
    }
}

fn note_alert_inner(
    db: &Connection,
    event: &Event,
    held: bool,
    now: i64,
) -> rusqlite::Result<bool> {
    let admins = recipients(db, event)?;
    if admins.is_empty() {
        return Ok(false);
    }
    let key = [REPEAT_PREFIX, event.kind.key()].concat();
    if event.kind.is_app_alert() {
        let address = event.address.as_deref().unwrap_or(&event.subject);
        let lately: i64 = db.query_row(
            "SELECT COUNT(*) FROM alerts_sent WHERE kind = ?1 AND subject = ?2 AND at > ?3",
            params![APP_COUNT, address, now - 60 * 60],
            |row| row.get(0),
        )?;
        if lately >= alerts::monitors::PER_MONITOR_HOUR {
            return Ok(false);
        }
        db.execute(
            "INSERT INTO alerts_sent (kind, subject, at) VALUES (?1, ?2, ?3)",
            params![APP_COUNT, address, now],
        )?;
    } else {
        if alerts::repeats(db, event, &key, now)? {
            return Ok(false);
        }
        db.execute(
            "DELETE FROM alerts_sent WHERE at < ?1 AND kind LIKE 'inbox%'",
            [now - 8 * 24 * 60 * 60],
        )?;
        db.execute(
            "INSERT INTO alerts_sent (kind, subject, at) VALUES (?1, ?2, ?3)",
            params![key, alerts::repeat_key(event), now],
        )?;
    }
    let (title, mut body) = alerts::title_and_message(event.kind, &event.subject);
    // The same line the places get: which invite and which apps.
    if event.kind == EventKind::MemberJoined
        && let Some(note) = alerts::join_note(db, &event.subject)?
    {
        body.push('\n');
        body.push_str(&note);
    }
    let thing = event.address.as_deref().map(|thing| {
        if event.kind.is_app_alert() {
            [crate::events::APP, thing].concat()
        } else {
            thing.to_string()
        }
    });
    for admin in admins {
        add(db, admin, event.kind.key(), &title, &body, now)?;
        // The one just added: ids only grow.
        db.execute(
            "UPDATE notifications SET held = ?2, thing = ?3
              WHERE id = (SELECT MAX(id) FROM notifications WHERE account_id = ?1)",
            params![admin, held, thing],
        )?;
    }
    Ok(true)
}

/// "Your access ends on <day>": one notification, written in the same
/// transaction that marks the warning sent.
pub fn note_access_ends(
    db: &Connection,
    account: i64,
    title: &str,
    body: &str,
    now: i64,
) -> rusqlite::Result<()> {
    add(db, account, ACCESS_ENDS, title, body, now)
}

/// "New sign-in to your account": in the bell of the person whose account it
/// is, written in the same transaction as the sign-in.
pub fn note_own_sign_in(db: &Connection, account: i64, now: i64) -> rusqlite::Result<()> {
    let language = Language::default();
    let title = Text::OwnSignInTitle.say(language);
    let body = Text::OwnSignInBody.say(language);
    add(db, account, OWN_SIGN_IN, &title, &body, now)
}

/// What this person may see: their own rows, and alerts only while they are
/// an admin (someone moved down to member keeps their access notices only).
const VISIBLE: &str =
    "account_id = ?1 AND (?2 = 1 OR kind IN ('access_ends', 'report', 'own_sign_in'))";

/// How many of this person's notifications are unread.
pub fn unread_count(db: &Connection, account: i64, admin: bool) -> rusqlite::Result<i64> {
    db.query_row(
        &format!("SELECT COUNT(*) FROM notifications WHERE {VISIBLE} AND read_at IS NULL"),
        params![account, admin],
        |row| row.get(0),
    )
}

/// The newest notification this person can see, as its id and when it was
/// made (zeros when none): an open page watches it to sound for a new one
/// (#587). The time is there because a deleted newest one's id is given to
/// the next.
pub fn latest(db: &Connection, account: i64, admin: bool) -> rusqlite::Result<(i64, i64)> {
    let found = db.query_row(
        &format!(
            "SELECT id, created_at FROM notifications WHERE {VISIBLE} ORDER BY id DESC LIMIT 1"
        ),
        params![account, admin],
        |row| Ok((row.get(0)?, row.get(1)?)),
    );
    match found {
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok((0, 0)),
        other => other,
    }
}

/// One page for the bell, newest first (by id, so Older never skips or
/// repeats one): those with an id below `before` (all, when `None`), only
/// the unread ones when `unread_only`, at most `most`, and whether more
/// remain past them.
pub fn page(
    db: &Connection,
    account: i64,
    admin: bool,
    before: Option<i64>,
    unread_only: bool,
    most: i64,
) -> rusqlite::Result<(Vec<Notification>, bool)> {
    let unread = if unread_only {
        " AND read_at IS NULL"
    } else {
        ""
    };
    let mut statement = db.prepare(&format!(
        "SELECT id, kind, title, body, created_at, read_at IS NULL, link, held, thing FROM notifications
          WHERE {VISIBLE} AND id < ?3{unread}
          ORDER BY id DESC LIMIT ?4"
    ))?;
    let mut rows = statement
        .query_map(
            params![account, admin, before.unwrap_or(i64::MAX), most + 1],
            |row| {
                let kind: String = row.get(1)?;
                let link: String = row.get(6)?;
                let thing: Option<String> = row.get(8)?;
                Ok(Notification {
                    id: row.get(0)?,
                    link: opens(db, &link, &kind, thing.as_deref())?,
                    kind,
                    title: row.get(2)?,
                    body: row.get(3)?,
                    created_at: row.get(4)?,
                    unread: row.get(5)?,
                    held: row.get(7)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = rows.len() as i64 > most;
    rows.truncate(usize::try_from(most).unwrap_or(0));
    Ok((rows, more))
}

/// Marks the shown ones read.
pub fn mark_read(db: &Connection, account: i64, ids: &[i64], now: i64) -> rusqlite::Result<()> {
    let mut statement = db.prepare(
        "UPDATE notifications SET read_at = ?3
          WHERE id = ?1 AND account_id = ?2 AND read_at IS NULL",
    )?;
    for id in ids {
        statement.execute(params![id, account, now])?;
    }
    Ok(())
}

/// Marks every one this person can see read (the bell's "Mark all read").
pub fn mark_all_read(db: &Connection, account: i64, admin: bool, now: i64) -> rusqlite::Result<()> {
    db.execute(
        &format!("UPDATE notifications SET read_at = ?3 WHERE {VISIBLE} AND read_at IS NULL"),
        params![account, admin, now],
    )?;
    Ok(())
}

/// Deletes one of this person's notifications (someone else's id changes
/// nothing).
pub fn delete(db: &Connection, account: i64, id: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM notifications WHERE id = ?1 AND account_id = ?2",
        params![id, account],
    )?;
    Ok(())
}

/// Deletes this person's read notifications.
pub fn delete_read(db: &Connection, account: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM notifications WHERE account_id = ?1 AND read_at IS NOT NULL",
        [account],
    )?;
    Ok(())
}

/// The hourly tidy-up: read ones made more than [`READ_KEEP_DAYS`] days ago go; unread
/// ones stay.
pub fn tidy(db: &Connection, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM notifications WHERE read_at IS NOT NULL AND created_at < ?1",
        [now - READ_KEEP_DAYS * 24 * 60 * 60],
    )?;
    Ok(())
}
