//! The email about a sign-in from somewhere new to one's own account
//! (0.0.6). It goes only to the person whose account it is, at the address
//! they confirmed; the sign-in itself never waits for it. In their bell it is
//! noted by [`crate::alerts::member_signed_in_from_new`]; for an admin it is the
//! alert "signed in from somewhere new".

use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};

use crate::db::{Db, DbError};
use crate::mail::{Mail, Message};
use crate::web::text::{Language, Text};

const EVERY: Duration = Duration::from_secs(20);
/// One that waited longer (Bottleship was off) is no longer sent.
const STALE: i64 = 24 * 60 * 60;
/// The most sent in one go.
const AT_ONCE: i64 = 50;

/// Notes that an account's person is owed the email.
pub(crate) fn queue(db: &Connection, account: i64, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO sign_in_mail (account_id, at) VALUES (?1, ?2)",
        (account, now),
    )?;
    Ok(())
}

/// Takes what waits: the confirmed addresses to write to, each once. Taken
/// ones are gone, so a failed send is logged and not tried again.
fn take(db: &mut Connection, now: i64) -> rusqlite::Result<Vec<String>> {
    let transaction = db.transaction()?;
    let last: Option<i64> = transaction
        .query_row(
            "SELECT id FROM sign_in_mail ORDER BY id LIMIT 1 OFFSET ?1",
            [AT_ONCE - 1],
            |row| row.get(0),
        )
        .optional()?;
    let last = last.unwrap_or(i64::MAX);
    let to = transaction
        .prepare(
            "SELECT DISTINCT a.email FROM sign_in_mail m JOIN accounts a ON a.id = m.account_id
              WHERE m.id <= ?1 AND m.at > ?2 AND a.email IS NOT NULL AND a.email_confirmed = 1",
        )?
        .query_map((last, now - STALE), |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    transaction.execute("DELETE FROM sign_in_mail WHERE id <= ?1", [last])?;
    transaction.commit()?;
    Ok(to)
}

/// One round: sends what waits. Without mail set up it is only cleared away.
pub async fn send_waiting(db: &Db, mail: &Mail, now: i64) -> Result<(), DbError> {
    // Read first: the table is empty nearly always, and an idle Bottleship
    // writes nothing.
    let any = db
        .read(|db| {
            db.query_row("SELECT EXISTS (SELECT 1 FROM sign_in_mail)", [], |row| {
                row.get::<_, bool>(0)
            })
        })
        .await?;
    if !any {
        return Ok(());
    }
    let to = db.call(move |db| take(db, now)).await?;
    if !mail.is_set_up().await.unwrap_or(false) {
        return Ok(());
    }
    let language = Language::default();
    let subject = Text::OwnSignInTitle.say(language);
    let body = Text::OwnSignInBody.say(language);
    let messages: Vec<Message> = to
        .iter()
        .filter_map(|to| Message::new(to, &subject, &body).ok())
        .collect();
    if let Err(error) = mail.send_all(messages, now).await {
        crate::mail::log_failure(&error);
    }
    Ok(())
}

/// Sends the emails for as long as Bottleship runs.
pub async fn keep_sending(db: Db, mail: Mail) {
    let mut every = tokio::time::interval(EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let now = jiff::Timestamp::now().as_second();
        if let Err(error) = send_waiting(&db, &mail, now).await {
            eprintln!("Bottleship could not send the emails about new sign-ins: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_a_confirmed_address_is_written_to_and_only_once() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let add = |name: &str, confirmed: bool| -> i64 {
            db.execute(
                "INSERT INTO accounts (username, username_key, password_hash, role, email, email_confirmed, created_at)
                 VALUES (?1, ?1, 'x', 'member', ?1 || '@example.org', ?2, 1)",
                (name, confirmed),
            )
            .unwrap();
            db.last_insert_rowid()
        };
        let (robin, sam, kim) = (add("robin", true), add("sam", false), add("kim", true));
        for (account, at) in [
            (robin, 1_000_000),
            (robin, 1_000_001),
            (sam, 1_000_000),
            (kim, 5),
        ] {
            queue(&db, account, at).unwrap();
        }
        assert_eq!(take(&mut db, 1_000_010).unwrap(), ["robin@example.org"]);
        assert!(take(&mut db, 1_000_010).unwrap().is_empty());
    }
}
