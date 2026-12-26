//! A person's own data (roadmap step 21, f34): downloading it, and deleting
//! their own account.
//!
//! The web page asks for the same fresh proof as for changing a way in (the
//! Bottleship password, or a sign-in in the last 10 minutes) before calling
//! either, so a stolen login cookie alone can't copy or erase an account.
//!
//! The download is built from an **explicit list of fields**. It never has a
//! password hash, a two-factor secret, a recovery code, a session token or a
//! sign-in ticket; a test searches the file for each of them.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

use super::activity::{self, Event, Record};
use super::directory::{Rank, name_and_owner, remove_account};
use super::external::is_no_password;
use super::service::{Auth, AuthError};
use super::{AccountId, UserSession};
use crate::web::text::{Language, Text};

/// The file is always in the default language: it is data, and the same
/// words must mean the same in every copy.
fn said(text: Text) -> String {
    text.say(Language::default()).into_owned()
}

/// What the download is sent as, and the name the browser saves it under.
pub const DOWNLOAD_TYPE: &str = "application/json; charset=utf-8";
pub const DOWNLOAD_DISPOSITION: &str = "attachment; filename=\"bottleship-my-data.json\"";

/// Events whose `subject` is an account's name: the only ones matched by
/// name in the download.
const ABOUT_AN_ACCOUNT: [Event; 13] = [
    Event::AccountCreated,
    Event::RoleChanged,
    Event::GroupsChanged,
    Event::PasswordReset,
    Event::TwoFactorReset,
    Event::EmailSet,
    Event::EmailRemoved,
    Event::InviteUsed,
    Event::AdminAlertRaised,
    Event::AccessEnded,
    Event::AccountLocked,
    Event::AccountUnlocked,
    Event::AccessChanged,
];

/// Most activity entries put in the download.
const ACTIVITY_LIMIT: i64 = 5000;

/// What deleting one's own account came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnDelete {
    /// The account is gone, with every login. `username` is what it was
    /// called.
    Deleted { username: String },
    /// The first Admin's account can't be deleted: Bottleship always needs one.
    IsOwner,
    /// There was no such account any more.
    Gone,
}

impl Auth {
    /// Everything Bottleship keeps about this account, as a JSON file's text.
    /// `None` if the account is gone. Logged.
    pub async fn export_own_data(
        &self,
        who: &UserSession,
        from: IpAddr,
        now: i64,
    ) -> Result<Option<String>, AuthError> {
        let id = who.account_id();
        self.run(move |db, _| {
            let Some(data) = collect(db, id, now)? else {
                return Ok(None);
            };
            activity::record(
                db,
                now,
                Record::new(Event::DownloadedOwnData, Some(id), Some(from)),
            )?;
            // Pretty-printed: the person may open it in a text editor.
            let text = serde_json::to_string_pretty(&data).map_err(|error| {
                eprintln!("Bottleship could not write a person's data file: {error}");
                AuthError::Interrupted
            })?;
            Ok(Some(text))
        })
        .await
    }

    /// Deletes the account of the person asking: its logins, sessions,
    /// two-factor, ways in and group places go in the same transaction. The
    /// first Admin can't (refused here, not only hidden on the page). Logged
    /// with the name it had.
    pub async fn delete_own_account(
        &self,
        who: &UserSession,
        from: IpAddr,
        now: i64,
    ) -> Result<OwnDelete, AuthError> {
        let id = who.account_id();
        self.run(move |db, _| {
            let Some((username, owner)) = name_and_owner(db, id)? else {
                return Ok(OwnDelete::Gone);
            };
            if owner {
                return Ok(OwnDelete::IsOwner);
            }
            // Written first, while the account still has its name to copy
            // into the entry; the entry outlives the account.
            activity::record(
                db,
                now,
                Record::new(Event::DeletedOwnAccount, Some(id), Some(from)).subject(&username),
            )?;
            remove_account(db, id)?;
            Ok(OwnDelete::Deleted { username })
        })
        .await
    }
}

/// One of the member's reports: number, kind, title, text, page, app, state,
/// sent and last changed times.
type ReportRow = (
    i64,
    String,
    String,
    String,
    String,
    String,
    String,
    i64,
    i64,
);

/// The download's content.
fn collect(db: &Connection, id: AccountId, now: i64) -> rusqlite::Result<Option<Value>> {
    type Row = (
        String,
        String,
        bool,
        String,
        i64,
        Option<String>,
        bool,
        String,
    );
    let row: Option<Row> = db
        .prepare(
            "SELECT username, role, owner, rank, created_at, email, email_confirmed, password_hash
             FROM accounts WHERE id = ?1",
        )?
        .query_row([id.get()], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
            ))
        })
        .optional()?;
    let Some((username, role, owner, rank, created_at, email, email_confirmed, hash)) = row else {
        return Ok(None);
    };
    let rank = Rank::from_columns(owner, &role, &rank);

    let groups: Vec<String> = db
        .prepare(
            "SELECT g.name FROM group_members m JOIN groups g ON g.id = m.group_id
             WHERE m.account_id = ?1 ORDER BY g.name_key",
        )?
        .query_map([id.get()], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;

    let two_factor: bool = db
        .prepare(
            "SELECT EXISTS (SELECT 1 FROM second_steps
                            WHERE account_id = ?1 AND confirmed_at IS NOT NULL)",
        )?
        .query_row([id.get()], |row| row.get(0))?;

    // Ways to sign in, by the service's name only: never the person's id
    // there.
    let mut ways: Vec<String> = Vec::new();
    if !is_no_password(&hash) {
        ways.push(said(Text::WayBottleshipPassword));
    }
    let mut links = db.prepare(
        "SELECT service FROM account_logins WHERE account_id = ?1 ORDER BY added_at, service",
    )?;
    let services: Vec<String> = links
        .query_map([id.get()], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for service in services {
        ways.push(match service.as_str() {
            "jellyfin" => said(Text::WayJellyfin),
            "plex" => said(Text::WayPlex),
            other => {
                let label: Option<String> = other
                    .strip_prefix("provider:")
                    .and_then(|number| number.parse::<i64>().ok())
                    .map(|number| {
                        db.prepare("SELECT label FROM login_providers WHERE id = ?1")?
                            .query_row([number], |row| row.get(0))
                            .optional()
                    })
                    .transpose()?
                    .flatten();
                label.unwrap_or_else(|| said(Text::WayRemovedService))
            }
        });
    }

    let browsers: Vec<Value> = db
        .prepare(
            "SELECT created_at, last_seen_at, expires_at FROM sessions
             WHERE account_id = ?1 ORDER BY created_at",
        )?
        .query_map([id.get()], |row| {
            Ok(json!({
                "signed_in_at": row.get::<_, i64>(0)?,
                "last_used_at": row.get::<_, i64>(1)?,
                "valid_until": row.get::<_, i64>(2)?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;

    // Entries where they acted, or where an event about the account names
    // it. Two guards against another person's entries: nothing from before
    // this account was made (a number is given out again once the newest
    // account is deleted), and a name is only matched for events that are
    // about an account, never for groups, pages, settings or addresses that
    // happen to be spelled the same. The address an entry came from is only
    // theirs when they acted, and never for a failed attempt, which may
    // have been someone else's.
    let about_accounts = ABOUT_AN_ACCOUNT
        .iter()
        .map(|event| format!("'{}'", event.key()))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT at, actor_id, actor_name, event, subject, before, after, address
         FROM activity
         WHERE at >= ?4
           AND (actor_id = ?1
                OR (subject IS NOT NULL AND lower(subject) = lower(?2)
                    AND event IN ({about_accounts})))
         ORDER BY id DESC LIMIT ?3"
    );
    let failed_attempt = [Event::SignInFailed.key(), Event::WrongCode.key()];
    let activity: Vec<Value> = db
        .prepare(&sql)?
        .query_map((id.get(), &username, ACTIVITY_LIMIT, created_at), |row| {
            let actor: Option<i64> = row.get(1)?;
            let event: String = row.get(3)?;
            let they_acted = actor == Some(id.get());
            let address: Option<String> = row.get(7)?;
            let theirs = they_acted && !failed_attempt.contains(&event.as_str());
            Ok(json!({
                "at": row.get::<_, i64>(0)?,
                "by": if they_acted { Value::String(said(Text::DataFileYou)) } else { json!(row.get::<_, Option<String>>(2)?) },
                "event": event,
                "about": row.get::<_, Option<String>>(4)?,
                "before": row.get::<_, Option<String>>(5)?,
                "after": row.get::<_, Option<String>>(6)?,
                "address": if theirs { json!(address) } else { Value::Null },
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;

    let (high_contrast, larger_text, less_motion, colour_set): (bool, bool, bool, Option<String>) = db
        .prepare(
            "SELECT high_contrast, larger_text, less_motion, colour_set FROM accounts WHERE id = ?1",
        )?
        .query_row([id.get()], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
    let rows_a_page: Option<i64> = db
        .prepare("SELECT rows_a_page FROM accounts WHERE id = ?1")?
        .query_row([id.get()], |row| row.get(0))?;

    let invite: Option<i64> = db
        .prepare(
            "SELECT i.made_at FROM invite_uses u JOIN invites i ON i.id = u.invite_id
             WHERE u.account_id = ?1 ORDER BY u.used_at DESC LIMIT 1",
        )?
        .query_row([id.get()], |row| row.get(0))
        .optional()?;

    // By number: a board's name may be one they can't see any more.
    let home_boards: Vec<Value> = db
        .prepare(
            "SELECT hub_site_id, dashboard_id FROM account_home_boards
             WHERE account_id = ?1 ORDER BY hub_site_id",
        )?
        .query_map([id.get()], |row| {
            Ok(json!({
                "site": row.get::<_, i64>(0)?,
                "board": row.get::<_, i64>(1)?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;

    // The member's own reports, with the replies they may see: the team's
    // answers and their own follow-ups. Never team notes, the admin it is
    // handed to, the urgent mark, or another member's reports. Pictures by
    // number and size only; the pictures themselves are in Bottleship.
    let report_rows: Vec<ReportRow> = db
        .prepare(
            "SELECT id, kind, title, body, page, app, status, created_at, updated_at
             FROM reports WHERE account_id = ?1 ORDER BY id",
        )?
        .query_map([id.get()], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut reports: Vec<Value> = Vec::new();
    for (report, kind, title, body, page, app, status, sent, updated) in report_rows {
        let replies: Vec<Value> = db
            .prepare(
                "SELECT side, body, created_at FROM report_replies
                 WHERE report_id = ?1 AND entry = 'reply' ORDER BY created_at, id",
            )?
            .query_map([report], |row| {
                let side: String = row.get(0)?;
                Ok(json!({
                    "from": if side == "member" { "you" } else { "team" },
                    "text": row.get::<_, String>(1)?,
                    "at": row.get::<_, i64>(2)?,
                }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let pictures: Vec<Value> = db
            .prepare(
                "SELECT id, width, height, created_at FROM report_images
                 WHERE report_id = ?1 ORDER BY id",
            )?
            .query_map([report], |row| {
                Ok(json!({
                    "picture": row.get::<_, i64>(0)?,
                    "width": row.get::<_, i64>(1)?,
                    "height": row.get::<_, i64>(2)?,
                    "added_at": row.get::<_, i64>(3)?,
                }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        reports.push(json!({
            "number": report,
            "kind": kind,
            "title": title,
            "text": body,
            "page": page,
            "app": app,
            "status": status,
            "sent_at": sent,
            "updated_at": updated,
            "pictures": pictures,
            "replies": replies,
        }));
    }

    Ok(Some(json!({
        "made_at": now,
        "account": {
            "name": username,
            "rank": rank.name(),
            "groups": groups,
            "created_at": created_at,
            "email": email,
            "email_confirmed": email.is_some() && email_confirmed,
            "two_factor_on": two_factor,
            "ways_to_sign_in": ways,
            "how_bottleship_looks_for_me": {
                "high_contrast": high_contrast,
                "larger_text": larger_text,
                "less_motion": less_motion,
                "colours": colour_set,
                // 0 is all.
                "rows_a_page": rows_a_page,
            },
            "home_boards": home_boards,
        },
        "signed_in_browsers": browsers,
        "activity": activity,
        "reports": reports,
        "joined_with_invite_made_at": invite,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #518: the download holds the member's own reports and the replies sent
    /// to them, never another member's, and never the team's notes.
    #[test]
    fn the_download_has_my_reports_and_replies_but_no_team_notes_or_other_reports()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        crate::db::migrate(&mut db)?;
        db.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at) VALUES
                 (1, 'Sam', 'sam', 'x', 'admin', 0), (2, 'Robin', 'robin', 'x', 'member', 0),
                 (3, 'Kim', 'kim', 'x', 'member', 0);
             INSERT INTO reports (id, account_id, kind, title, body, page, version, app, status,
                                  assigned_to, urgent, created_at, updated_at) VALUES
                 (1, 2, 'problem', 'My title', 'My words', '/x', '0.0.4', 'Jellyfin', 'open', 1, 1, 10, 12),
                 (2, 3, 'problem', 'Kim secret title', 'Kim words', '/', '0.0.4', '', 'new', NULL, 0, 11, 11);
             INSERT INTO report_replies (id, report_id, account_id, entry, side, body, created_at) VALUES
                 (1, 1, 1, 'reply', 'admin', 'Admin answer', 13),
                 (2, 1, 1, 'note', 'admin', 'TEAM NOTE secret', 14),
                 (3, 1, 2, 'reply', 'member', 'My follow-up', 15),
                 (4, 2, 1, 'reply', 'admin', 'Answer to Kim', 16);
             INSERT INTO report_images (id, report_id, png, width, height, created_at) VALUES
                 (1, 1, x'89504e47', 40, 30, 10), (2, 2, x'89504e47', 5, 5, 11);",
        )?;
        let data = collect(&db, AccountId::new(2), 100)?.ok_or("no data")?;
        let text = data.to_string();
        for secret in [
            "TEAM NOTE",
            "Kim",
            "assigned",
            "urgent",
            "89504e47",
            "Answer to Kim",
        ] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
        let reports = data["reports"].as_array().ok_or("no reports")?;
        assert_eq!(reports.len(), 1);
        let one = &reports[0];
        assert_eq!(one["title"], "My title");
        assert_eq!(one["text"], "My words");
        assert_eq!(one["status"], "open");
        assert_eq!(one["sent_at"], 10);
        assert_eq!(one["pictures"].as_array().map(Vec::len), Some(1));
        let replies: Vec<(&str, &str)> = one["replies"]
            .as_array()
            .ok_or("no replies")?
            .iter()
            .map(|r| {
                (
                    r["from"].as_str().unwrap_or(""),
                    r["text"].as_str().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            replies,
            vec![("team", "Admin answer"), ("you", "My follow-up")]
        );
        Ok(())
    }
}
