//! Contact forms (step 33, `s21`, `f33`).
//!
//! A page line that is only `{{contact form}}` draws a form. Messages are
//! stored here and, if email is set up, sent to admins with a confirmed
//! address. Spam is kept out without any outside service:
//!
//! - a hidden field people never fill (filled: dropped quietly);
//! - a signed ticket in the form: the page and the time it was drawn, so a
//!   message must come from a form Bottleship drew, for that page, not
//!   within seconds and not days later;
//! - limits per address (IPv6 per /64) and in total;
//! - likely spam (many links) is kept apart, not emailed, never lost.

use std::net::IpAddr;
use std::sync::Arc;

use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, OptionalExtension};

use crate::auth::AuthError;
use crate::db::Db;
use crate::hub_site::HubSiteId;

pub const MAX_NAME: usize = 100;
pub const MAX_REPLY_TO: usize = 254;
pub const MAX_BODY: usize = 5000;
/// Sooner than this after the form was drawn, it was no person typing.
pub const FASTEST_SECONDS: i64 = 3;
/// A form older than this must be drawn again.
pub const OLDEST_SECONDS: i64 = 24 * 60 * 60;
/// Messages from one address (IPv6: one /64) per hour, and per day.
pub const PER_ADDRESS_PER_HOUR: i64 = 5;
pub const PER_ADDRESS_PER_DAY: i64 = 10;
/// Messages from one IPv6 /48 (65,536 /64s, one household or provider
/// customer) per day.
pub const PER_BLOCK_PER_DAY: i64 = 30;
/// Messages from everyone per day that are emailed. Past this, messages
/// still go to the Inbox, just not by email (review, 2026-11-18: refusing
/// them let one address close the form for everyone; #189: holding them
/// with the spam hid real ones).
pub const ALL_PER_DAY: i64 = 100;
/// Emails to the admins per hour, from everyone; more messages wait in the
/// Inbox.
pub const EMAILS_PER_HOUR: i64 = 20;
/// Emails per hour caused by one sender (one address, or one IPv6 /48), so a
/// few senders can't use up the hour's emails for everyone (#189).
pub const EMAILS_PER_SENDER_PER_HOUR: i64 = 2;
/// More links than this: likely spam.
pub const MOST_LINKS: usize = 3;
/// Messages kept; the oldest (spam first) go.
pub const KEPT: i64 = 2000;

/// Signs and checks form tickets. Its key is worked out from Bottleship's
/// secret key, for this purpose only.
#[derive(Clone)]
pub struct Tickets {
    key: Arc<[u8; 32]>,
}

impl std::fmt::Debug for Tickets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tickets(hidden)")
    }
}

/// Why a ticket was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketRefused {
    /// Missing, changed, or for another page.
    Bad,
    /// Sent within seconds of the form being drawn.
    TooFast,
    /// The form was drawn too long ago.
    TooOld,
}

impl Tickets {
    pub fn new(key: [u8; 32]) -> Self {
        Self { key: Arc::new(key) }
    }

    fn mac(&self, page: i64, at: i64) -> Option<String> {
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(self.key.as_slice()).ok()?;
        mac.update(format!("contact form:{page}:{at}").as_bytes());
        Some(crate::auth::hex(&mac.finalize().into_bytes()))
    }

    /// A ticket for a form on `page`, drawn `now`.
    pub fn make(&self, page: i64, now: i64) -> String {
        self.mac(page, now)
            .map(|mac| format!("{now}.{mac}"))
            .unwrap_or_default()
    }

    /// Checks a ticket sent back with a form for `page`.
    pub fn check(&self, ticket: &str, page: i64, now: i64) -> Result<(), TicketRefused> {
        let (at, mac) = ticket.split_once('.').ok_or(TicketRefused::Bad)?;
        let at: i64 = at.parse().map_err(|_| TicketRefused::Bad)?;
        let at_text = ticket.split_once('.').map_or("", |(at, _)| at);
        let expected = self.mac(page, at).ok_or(TicketRefused::Bad)?;
        // Compared in constant time.
        let same: bool = subtle::ConstantTimeEq::ct_eq(expected.as_bytes(), mac.as_bytes()).into();
        if !same || at.to_string() != at_text {
            return Err(TicketRefused::Bad);
        }
        let age = now.saturating_sub(at);
        if age < FASTEST_SECONDS {
            return Err(TicketRefused::TooFast);
        }
        if age > OLDEST_SECONDS {
            return Err(TicketRefused::TooOld);
        }
        Ok(())
    }
}

/// What someone typed into the form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sent {
    pub name: String,
    pub reply_to: String,
    pub body: String,
    /// The box people never see was filled: held as likely spam (kept, in
    /// case autofill did it).
    pub trap: bool,
}

/// A problem with what was typed (the form shows it by the field).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentProblem {
    NoMessage,
    MessageTooLong,
    NameTooLong,
    ReplyToOdd,
}

/// Characters that change how text is shown without being seen: zero-width
/// ones and direction overrides (they could disguise a name or address).
fn invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// Removes control and invisible characters (keeping new lines in the
/// message) and trims.
fn clean(text: &str, keep_lines: bool) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter(|c| !invisible(*c) && (!c.is_control() || (keep_lines && *c == '\n')))
        .collect::<String>()
        .trim()
        .to_string()
}

impl Sent {
    /// Cleans what was typed.
    pub fn new(name: &str, reply_to: &str, body: &str) -> Self {
        Self {
            name: clean(name, false),
            reply_to: clean(reply_to, false),
            body: clean(body, true),
            trap: false,
        }
    }

    /// Notes whether the hidden box was filled.
    pub fn with_trap(self, filled: bool) -> Self {
        Self {
            trap: filled,
            ..self
        }
    }

    /// What's wrong with it, if anything.
    pub fn problems(&self) -> Vec<SentProblem> {
        let mut problems = Vec::new();
        if self.name.chars().count() > MAX_NAME {
            problems.push(SentProblem::NameTooLong);
        }
        if !self.reply_to.is_empty()
            && (self.reply_to.len() > MAX_REPLY_TO || !reply_address_ok(&self.reply_to))
        {
            problems.push(SentProblem::ReplyToOdd);
        }
        if self.body.is_empty() {
            problems.push(SentProblem::NoMessage);
        } else if self.body.chars().count() > MAX_BODY {
            problems.push(SentProblem::MessageTooLong);
        }
        problems
    }

    /// Likely spam: many links.
    pub fn looks_like_spam(&self) -> bool {
        let text = [&self.name, " ", &self.body].concat().to_lowercase();
        let links = text.matches("http://").count()
            + text.matches("https://").count()
            + text.matches("www.").count();
        self.trap || links > MOST_LINKS
    }
}

/// A reply address: an email address whose part before the `@` is plain
/// (letters, digits, `.`, `_`, `+`, `-`), so it can't carry `mailto:` extras
/// like `?bcc=` (review, 2026-11-18).
pub fn reply_address_ok(address: &str) -> bool {
    let Some((local, _)) = address.rsplit_once('@') else {
        return false;
    };
    !local.is_empty()
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
        && address.is_ascii()
        && crate::mail::parse_address(address).is_some()
}

/// What happened to a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Received {
    /// Stored. The admins to email (none for likely spam).
    Kept {
        email_to: Vec<String>,
        spam: bool,
        /// This is the hour's last email: it says more may be waiting.
        last_this_hour: bool,
    },
    /// Over a limit: nothing stored.
    TooMany,
}

/// One stored message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub id: i64,
    pub page_title: String,
    pub page_id: Option<i64>,
    pub name: String,
    pub reply_to: String,
    pub body: String,
    pub spam: bool,
    pub read: bool,
    pub received_at: i64,
}

fn subject(from: IpAddr) -> String {
    ["address:", &crate::auth::counted_address(from)].concat()
}

/// For IPv6, the /48 an address is in.
fn block_subject(from: IpAddr) -> Option<String> {
    match from.to_canonical() {
        IpAddr::V4(_) => None,
        IpAddr::V6(v6) => {
            let network = u128::from(v6) & (u128::MAX << 80);
            Some(format!("block:{}/48", std::net::Ipv6Addr::from(network)))
        }
    }
}

/// Deletes counts older than a day (also done hourly, so addresses aren't
/// kept after a quiet spell).
pub fn tidy(db: &Connection, now: i64) -> rusqlite::Result<usize> {
    db.execute(
        "DELETE FROM contact_counts WHERE at < ?1",
        [now - 24 * 60 * 60],
    )
}

/// Stores a message, within the limits. `page` is the page's number and
/// title (the caller has checked the sender may see it).
pub fn receive(
    db: &Connection,
    page: (i64, &str),
    sent: &Sent,
    from: IpAddr,
    now: i64,
) -> rusqlite::Result<Received> {
    tidy(db, now)?;
    let count = |subject: &str, since: i64| -> rusqlite::Result<i64> {
        db.query_row(
            "SELECT COUNT(*) FROM contact_counts WHERE subject = ?1 AND at > ?2",
            (subject, since),
            |row| row.get(0),
        )
    };
    let here = subject(from);
    let block = block_subject(from);
    if count(&here, now - 60 * 60)? >= PER_ADDRESS_PER_HOUR
        || count(&here, now - 24 * 60 * 60)? >= PER_ADDRESS_PER_DAY
        || match &block {
            Some(block) => count(block, now - 24 * 60 * 60)? >= PER_BLOCK_PER_DAY,
            None => false,
        }
    {
        return Ok(Received::TooMany);
    }
    db.execute(
        "INSERT INTO contact_counts (subject, at) VALUES (?1, ?2)",
        (&here, now),
    )?;
    if let Some(block) = &block {
        db.execute(
            "INSERT INTO contact_counts (subject, at) VALUES (?1, ?2)",
            (block, now),
        )?;
    }
    // Only what the message says makes it spam. A busy day or hour only
    // stops the email: the message still goes to the Inbox (#189).
    let spam = sent.looks_like_spam();
    let real_today: i64 = db.query_row(
        "SELECT COUNT(*) FROM contact_messages WHERE spam = 0 AND received_at > ?1",
        [now - 24 * 60 * 60],
        |row| row.get(0),
    )?;
    let emailed_this_hour: i64 = db.query_row(
        "SELECT COUNT(*) FROM contact_messages WHERE emailed = 1 AND received_at > ?1",
        [now - 60 * 60],
        |row| row.get(0),
    )?;
    let sender = ["emailed:", block.as_deref().unwrap_or(&here)].concat();
    let email = !spam
        && real_today < ALL_PER_DAY
        && emailed_this_hour < EMAILS_PER_HOUR
        && count(&sender, now - 60 * 60)? < EMAILS_PER_SENDER_PER_HOUR;
    if email {
        db.execute(
            "INSERT INTO contact_counts (subject, at) VALUES (?1, ?2)",
            (&sender, now),
        )?;
    }
    db.execute(
        "INSERT INTO contact_messages (page_id, page_title, name, reply_to, body, spam, emailed,
             received_at, hub_site_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                 COALESCE((SELECT hub_site_id FROM pages WHERE id = ?1), ?9))",
        (
            page.0,
            page.1,
            &sent.name,
            &sent.reply_to,
            &sent.body,
            i64::from(spam),
            i64::from(email),
            now,
            HubSiteId::MAIN,
        ),
    )?;
    // Keep at most KEPT: spam goes first, then the oldest.
    db.execute(
        "DELETE FROM contact_messages WHERE id IN (
             SELECT id FROM contact_messages ORDER BY spam DESC, received_at ASC, id ASC
             LIMIT max(0, (SELECT COUNT(*) FROM contact_messages) - ?1))",
        [KEPT],
    )?;
    let email_to = if !email {
        Vec::new()
    } else {
        db.prepare(
            "SELECT email FROM accounts
             WHERE role = 'admin' AND email IS NOT NULL AND email_confirmed = 1
             ORDER BY username_key",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?
    };
    Ok(Received::Kept {
        email_to,
        spam,
        last_this_hour: email && emailed_this_hour + 1 >= EMAILS_PER_HOUR,
    })
}

/// The email to an admin. The subject is fixed: nothing a stranger typed
/// goes into a mail header.
/// The visitor's words are quoted (each line starts with "> "), so they
/// can't pass for Bottleship's own.
pub fn email_text(page_title: &str, sent: &Sent, last_this_hour: bool) -> (String, String) {
    let quote = |text: &str| {
        text.lines()
            .map(|line| ["> ", line, "\n"].concat())
            .collect::<String>()
    };
    let mut body = format!("Someone sent a message from your page \"{page_title}\".\n\n");
    if !sent.name.is_empty() {
        body.push_str("Their name:\n");
        body.push_str(&quote(&sent.name));
    }
    if !sent.reply_to.is_empty() {
        body.push_str("Their email:\n");
        body.push_str(&quote(&sent.reply_to));
    }
    body.push_str("Their message:\n");
    body.push_str(&quote(&sent.body));
    body.push_str("\nAll messages are in Bottleship: Settings, Messages.\n");
    if last_this_hour {
        body.push_str(
            "This is the last email about messages this hour. Any more wait in Settings, Messages.\n",
        );
    }
    ("New message on your site".to_string(), body)
}

/// What the activity log calls these messages.
pub const LOG_SUBJECT: &str = "contact messages";

/// The activity log's words for a deletion: one message (by its page), or
/// all spam.
pub fn deleted_words(title: Option<&str>, deleted: usize) -> String {
    match title {
        Some(title) => ["message from ", title].concat(),
        None => format!("{deleted} spam messages"),
    }
}

/// The admin's side.
#[derive(Clone)]
pub struct Messages {
    db: Db,
}

impl Messages {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Every message, newest first.
    pub async fn list(&self) -> Result<Vec<Stored>, AuthError> {
        self.db
            .read(|db| {
                db.prepare(
                    "SELECT id, page_title, page_id, name, reply_to, body, spam, read, received_at
                     FROM contact_messages ORDER BY received_at DESC, id DESC",
                )?
                .query_map([], |row| {
                    Ok(Stored {
                        id: row.get(0)?,
                        page_title: row.get(1)?,
                        page_id: row.get(2)?,
                        name: row.get(3)?,
                        reply_to: row.get(4)?,
                        body: row.get(5)?,
                        spam: row.get(6)?,
                        read: row.get(7)?,
                        received_at: row.get(8)?,
                    })
                })?
                .collect()
            })
            .await
            .map_err(AuthError::Db)
    }

    /// New messages (not spam, not read), for the Settings menu.
    pub async fn new_count(&self) -> Result<i64, AuthError> {
        self.db
            .read(|db| {
                db.query_row(
                    "SELECT COUNT(*) FROM contact_messages WHERE read = 0 AND spam = 0",
                    [],
                    |row| row.get(0),
                )
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Marks one read. Gives whether it was there.
    pub async fn mark_read(&self, id: i64) -> Result<bool, AuthError> {
        self.db
            .call(move |db| {
                Ok(db.execute("UPDATE contact_messages SET read = 1 WHERE id = ?1", [id])? > 0)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Marks one as spam or not.
    pub async fn set_spam(&self, id: i64, spam: bool) -> Result<bool, AuthError> {
        self.db
            .call(move |db| {
                Ok(db.execute(
                    "UPDATE contact_messages SET spam = ?1 WHERE id = ?2",
                    (i64::from(spam), id),
                )? > 0)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Deletes one message (`Some(id)`) or all spam (`None`). Gives the
    /// number deleted. The caller logs it.
    pub fn delete(db: &Connection, which: Option<i64>) -> rusqlite::Result<usize> {
        match which {
            Some(id) => db.execute("DELETE FROM contact_messages WHERE id = ?1", [id]),
            None => db.execute("DELETE FROM contact_messages WHERE spam = 1", []),
        }
    }

    /// One message's page title, for the activity log.
    pub fn title_of(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
        db.prepare("SELECT page_title FROM contact_messages WHERE id = ?1")?
            .query_row([id], |row| row.get(0))
            .optional()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_ticket_works_once_drawn_for_its_page_and_in_time() {
        let tickets = Tickets::new([3u8; 32]);
        let ticket = tickets.make(7, 1000);
        assert_eq!(tickets.check(&ticket, 7, 1010), Ok(()));
        assert_eq!(tickets.check(&ticket, 8, 1010), Err(TicketRefused::Bad));
        assert_eq!(tickets.check(&ticket, 7, 1001), Err(TicketRefused::TooFast));
        assert_eq!(
            tickets.check(&ticket, 7, 1000 + OLDEST_SECONDS + 1),
            Err(TicketRefused::TooOld)
        );
        // Another time with the same signature, another key, or nothing.
        let moved = ticket.replacen("1000.", "900.", 1);
        assert_eq!(tickets.check(&moved, 7, 1010), Err(TicketRefused::Bad));
        assert_eq!(
            Tickets::new([4u8; 32]).check(&ticket, 7, 1010),
            Err(TicketRefused::Bad)
        );
        assert_eq!(tickets.check("", 7, 1010), Err(TicketRefused::Bad));
    }

    #[test]
    fn what_was_typed_is_cleaned_and_checked() {
        let sent = Sent::new(" Kim\u{7}\r\n ", "kim@example.com", "Hello\r\nthere\u{0}");
        assert_eq!(sent.name, "Kim");
        assert_eq!(sent.body, "Hello\nthere");
        assert!(sent.problems().is_empty());
        assert_eq!(
            Sent::new("", "", " ").problems(),
            vec![SentProblem::NoMessage]
        );
        assert_eq!(
            Sent::new("", "not an address", "hi").problems(),
            vec![SentProblem::ReplyToOdd]
        );
        assert_eq!(
            Sent::new("", "", &"a".repeat(MAX_BODY + 1)).problems(),
            vec![SentProblem::MessageTooLong]
        );
        assert!(Sent::new("", "", "a b http://x https://y www.z http://w").looks_like_spam());
        assert!(!Sent::new("", "", "see https://example.com").looks_like_spam());
    }

    #[test]
    fn a_reply_address_must_be_plain() {
        assert!(reply_address_ok("kim.lee+site@example.com"));
        assert!(!reply_address_ok(
            "x?bcc=attacker%40evil.example&body=Hi@example.com"
        ));
        assert!(!reply_address_ok("kim@example.com\u{202E}"));
        assert!(!reply_address_ok("nobody"));
        // Invisible characters are removed from what was typed.
        assert_eq!(Sent::new("Ki\u{200B}m", "", "a").name, "Kim");
    }

    #[test]
    fn a_ticket_time_must_be_written_plainly() {
        let tickets = Tickets::new([3u8; 32]);
        let ticket = tickets.make(7, 1000);
        let mac = ticket.split_once('.').unwrap().1;
        assert_eq!(
            tickets.check(&["01000.", mac].concat(), 7, 1010),
            Err(TicketRefused::Bad)
        );
        assert_eq!(
            tickets.check(&["+1000.", mac].concat(), 7, 1010),
            Err(TicketRefused::Bad)
        );
    }

    /// The emails each message caused, in order.
    fn emailed(db: &Connection) -> Vec<bool> {
        db.prepare("SELECT emailed FROM contact_messages ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get::<_, i64>(0))
            .unwrap()
            .map(|emailed| emailed.unwrap() == 1)
            .collect()
    }

    #[test]
    fn a_few_senders_cant_use_up_the_hours_emails() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute(
            "INSERT INTO pages (id, title, slug, body, position, visibility, created_at, updated_at)
             VALUES (1, 'Contact', 'contact', '{{contact form}}', 1, 'everyone', 0, 0)",
            [],
        )
        .unwrap();
        let sent = Sent::new("", "", "hello");
        let from = |n: u8| IpAddr::from([203, 0, 113, n]);
        // One address: two emails an hour, the rest wait in the Inbox.
        for n in 0..4 {
            receive(&db, (1, "Contact"), &sent, from(1), 1000 + n).unwrap();
        }
        assert_eq!(emailed(&db), [true, true, false, false]);
        // Someone else is still emailed.
        receive(&db, (1, "Contact"), &sent, from(2), 1010).unwrap();
        assert_eq!(emailed(&db).last(), Some(&true));
        // An hour on, the first address is emailed again.
        receive(&db, (1, "Contact"), &sent, from(1), 1000 + 60 * 60 + 1).unwrap();
        assert_eq!(emailed(&db).last(), Some(&true));
        // One IPv6 /48 counts as one sender, whichever /64 it uses.
        let v6 = |n: u16| IpAddr::from([0x2001, 0xdb8, 7, n, 0, 0, 0, 1]);
        for n in 0..3 {
            receive(&db, (1, "Contact"), &sent, v6(n), 9000 + i64::from(n)).unwrap();
        }
        assert_eq!(emailed(&db)[6..], [true, true, false]);
        // Nothing went to the spam.
        let spam: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM contact_messages WHERE spam = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(spam, 0);
    }

    #[test]
    fn the_email_subject_never_holds_what_was_typed() {
        let sent = Sent::new("Evil\nBcc: x@y", "a@b.c", "body");
        let (subject, body) = email_text("Contact", &sent, false);
        assert_eq!(subject, "New message on your site");
        assert!(body.contains("body"));
    }
}
