//! Sending a report to Forgejo (#518 task 5).
//!
//! - The report stays in Bottleship's own database, the one true copy.
//!   Forgejo is an extra: a report becomes one issue, linked both ways.
//! - The token (issues: read and write, repository: read) is sealed with
//!   the key file, never shown again, never logged. Only the Admin connects.
//! - The issue holds the report's words **inside a code block** (the fence
//!   is longer than any run of backticks in the text), so `@names` and
//!   `#numbers` in it do nothing and a fence in the text can't break out.
//!   The sender's name is left out unless an admin ticks it.
//! - A random marker is saved before the first try. If the answer is lost,
//!   the retry looks for the marker among the issues first, so there is
//!   never a second issue.
//! - Automatic sending is refused for a public repository (anyone could read
//!   it) and stops if the repository is found public later.
//! - Sync (every five minutes): an issue closed makes the report Done; an
//!   issue reopened makes it Open; a report finished closes the issue; a
//!   report reopened reopens it. Forgejo's comments are never copied back to
//!   the member.

use rusqlite::{Connection, OptionalExtension, params};

use crate::auth::GitSealer;
use crate::fetch::{self, AppAddress, Request};
use crate::gitpublish::{HostKind, Repository};

/// The sealer's "site" and purpose for this token (site 0 belongs to no
/// site, so it can never open another site's secret).
const SEAL_SITE: i64 = 0;
const SEAL_PURPOSE: &str = "report-forgejo";

/// Which new reports are sent by themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auto {
    Off,
    Problems,
    All,
}

impl Auto {
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Problems => "problems",
            Self::All => "all",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [Self::Off, Self::Problems, Self::All]
            .into_iter()
            .find(|auto| auto.key() == key)
    }
}

/// What is saved about the connection (never the token).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    pub repository: Repository,
    pub automatic: Auto,
    pub include_name: bool,
    /// `None` until checked.
    pub is_private: Option<bool>,
}

/// Why Forgejo couldn't be used. The words are safe to show an admin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NotConnected,
    BadAddress,
    Unreachable,
    /// Forgejo said no: wrong token or too few rights.
    Refused(u16),
    BadAnswer,
    /// Plain `http` is only for an address at home.
    NeedsHttps,
}

/// Reads the repository address. Plain `http` only for a home address.
pub fn parse_repository(typed: &str) -> Result<Repository, Problem> {
    let repository = Repository::parse(HostKind::Forgejo, typed).ok_or(Problem::BadAddress)?;
    if repository.base.starts_with("http://") {
        // The token travels in the clear: only to a place at home. One rule
        // for every such check, the same that alerts and Mastodon use
        // (it reads `[2001:db8::1]` rightly, and takes no `127.1`).
        let at_home = AppAddress::parse_connection(&repository.base)
            .is_some_and(|address| crate::tokens::local_host(&address.host));
        if !at_home {
            return Err(Problem::NeedsHttps);
        }
    }
    Ok(repository)
}

fn address_of(repository: &Repository) -> Result<AppAddress, Problem> {
    AppAddress::parse_connection(&repository.base).ok_or(Problem::BadAddress)
}

async fn call(
    repository: &Repository,
    token: &str,
    method: &str,
    path: &str,
    json: Option<&str>,
) -> Result<fetch::Answer, Problem> {
    let address = address_of(repository)?;
    let auth = ["token ", token].concat();
    let headers = [
        ("Authorization", auth.as_str()),
        ("Accept", "application/json"),
    ];
    let request = Request {
        method,
        path,
        headers: &headers,
        json,
        form: None,
    };
    fetch::send(&address, &request)
        .await
        .map_err(|_| Problem::Unreachable)
}

fn repo_path(repository: &Repository) -> String {
    format!("/api/v1/repos/{}/{}", repository.owner, repository.name)
}

/// Asks Forgejo about the repository: gives whether it is private.
pub async fn check(repository: &Repository, token: &str) -> Result<bool, Problem> {
    let answer = call(repository, token, "GET", &repo_path(repository), None).await?;
    match answer.status {
        200 => {}
        status => return Err(Problem::Refused(status)),
    }
    let value: serde_json::Value =
        serde_json::from_str(&answer.body).map_err(|_| Problem::BadAnswer)?;
    value
        .get("private")
        .and_then(serde_json::Value::as_bool)
        .ok_or(Problem::BadAnswer)
}

pub fn connection(db: &Connection) -> rusqlite::Result<Option<Setup>> {
    let row: Option<(String, String, bool, Option<bool>)> = db
        .query_row(
            "SELECT repository, automatic, include_name, is_private FROM report_forge WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    Ok(
        row.and_then(|(repository, automatic, include_name, is_private)| {
            Some(Setup {
                repository: Repository::parse(HostKind::Forgejo, &repository)?,
                automatic: Auto::from_key(&automatic).unwrap_or(Auto::Off),
                include_name,
                is_private,
            })
        }),
    )
}

fn token(db: &Connection, sealer: &GitSealer) -> rusqlite::Result<Option<String>> {
    let sealed: Option<Vec<u8>> = db
        .query_row(
            "SELECT sealed_token FROM report_forge WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(sealed.and_then(|sealed| sealer.open(SEAL_SITE, SEAL_PURPOSE, &sealed)))
}

/// Saves a checked connection. Automatic stays off until chosen.
pub fn connect(
    db: &Connection,
    sealer: &GitSealer,
    repository: &Repository,
    secret: &str,
    is_private: bool,
    set_by: i64,
    now: i64,
) -> rusqlite::Result<bool> {
    let Ok(sealed) = sealer.seal(SEAL_SITE, SEAL_PURPOSE, secret) else {
        return Ok(false);
    };
    db.execute(
        "INSERT INTO report_forge (id, repository, sealed_token, is_private, connected_at, set_by)
         VALUES (1, ?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (id) DO UPDATE SET repository = excluded.repository,
            sealed_token = excluded.sealed_token, is_private = excluded.is_private,
            connected_at = excluded.connected_at, set_by = excluded.set_by",
        params![repository.shown(), sealed, is_private, now, set_by],
    )?;
    Ok(true)
}

pub fn disconnect(db: &Connection) -> rusqlite::Result<()> {
    db.execute("DELETE FROM report_forge", [])?;
    Ok(())
}

/// Saves the choices. Automatic is refused (`false`) while the repository is
/// public or not known to be private.
pub fn set_choices(db: &Connection, automatic: Auto, include_name: bool) -> rusqlite::Result<bool> {
    let private: Option<bool> = db
        .query_row(
            "SELECT is_private FROM report_forge WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    if automatic != Auto::Off && private != Some(true) {
        return Ok(false);
    }
    db.execute(
        "UPDATE report_forge SET automatic = ?1, include_name = ?2 WHERE id = 1",
        params![automatic.key(), include_name],
    )?;
    Ok(true)
}

/// A fence of backticks longer than any run in `text` (at least three).
pub fn fence_for(text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        if c == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat((longest + 1).max(3))
}

/// What goes into the issue.
pub struct Issue {
    pub title: String,
    pub body: String,
}

/// Builds the issue for a report. `link` is the report's address (may be
/// empty), `marker` the saved random mark.
#[allow(clippy::too_many_arguments)]
pub fn issue_for(
    title: &str,
    text: &str,
    by: &str,
    app: &str,
    kind: &str,
    include_name: bool,
    link: &str,
    marker: &str,
) -> Issue {
    let fence = fence_for(text);
    let mut body = String::new();
    if include_name {
        body.push_str(&format!("Sent by {}.\n\n", by.replace(['\n', '\r'], " ")));
    }
    body.push_str(&format!("Kind: {kind}\n"));
    if !app.is_empty() {
        // In a code span (one line, fenced longer than any backticks inside),
        // like the report's words, so it can't carry markdown or mentions.
        let app = app.replace(['\n', '\r'], " ");
        let tick = fence_for(&app);
        body.push_str(&format!("App: {tick} {app} {tick}\n"));
    }
    body.push_str(&format!("Bottleship version: {}\n\n", crate::VERSION));
    body.push_str(&format!("{fence}\n{text}\n{fence}\n"));
    if !link.is_empty() {
        body.push_str(&format!("\nReport in Bottleship: {link}\n"));
    }
    body.push_str(&format!("\n<!-- bottleship-report:{marker} -->\n"));
    Issue {
        // A word joiner after each "@" stops Forgejo reading "@name" in a
        // member's title as a mention that notifies someone (the body is
        // fenced already). It shows as nothing.
        title: title.replace(['\n', '\r'], " ").replace('@', "@\u{2060}"),
        body,
    }
}

/// The saved marker for a report, making and saving one the first time.
pub fn marker(db: &Connection, report: i64, now: i64) -> rusqlite::Result<Option<String>> {
    if let Some(found) = db
        .query_row(
            "SELECT marker FROM report_issues WHERE report_id = ?1",
            [report],
            |row| row.get(0),
        )
        .optional()?
    {
        return Ok(Some(found));
    }
    let Some(mark) = crate::gitpublish::new_secret() else {
        return Ok(None);
    };
    db.execute(
        "INSERT INTO report_issues (report_id, marker, made_at) VALUES (?1, ?2, ?3)",
        params![report, mark, now],
    )?;
    Ok(Some(mark))
}

/// The linked issue's number and address, once it exists.
pub fn linked(db: &Connection, report: i64) -> rusqlite::Result<Option<(i64, String, String)>> {
    db.query_row(
        "SELECT issue_number, issue_address, state FROM report_issues
         WHERE report_id = ?1 AND issue_number IS NOT NULL",
        [report],
        |row| {
            Ok((
                row.get(0)?,
                row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                row.get(2)?,
            ))
        },
    )
    .optional()
}

/// The address of a report's preview page.
pub fn preview_address(report: i64) -> String {
    format!("/admin/reports/forge/preview?id={report}")
}

/// Every linked report's issue: number, address and state, by report.
pub fn all_links(
    db: &Connection,
) -> rusqlite::Result<std::collections::HashMap<i64, (i64, String, String)>> {
    db.prepare(
        "SELECT report_id, issue_number, COALESCE(issue_address, ''), state FROM report_issues
         WHERE issue_number IS NOT NULL",
    )?
    .query_map([], |row| {
        Ok((row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?)))
    })?
    .collect()
}

/// Everything `send` reads from the database, in one go.
struct Plan {
    connection: Setup,
    secret: String,
    title: String,
    text: String,
    by: String,
    app: String,
    kind: String,
    marker: String,
}

fn plan(
    db: &Connection,
    sealer: &GitSealer,
    report: i64,
    now: i64,
) -> rusqlite::Result<Option<Plan>> {
    let Some(connection) = connection(db)? else {
        return Ok(None);
    };
    let Some(secret) = token(db, sealer)? else {
        return Ok(None);
    };
    let Some(marker) = marker(db, report, now)? else {
        return Ok(None);
    };
    let row: Option<(String, String, String, String, String)> = db
        .query_row(
            "SELECT r.title, r.body, a.username, r.app, r.kind
             FROM reports r JOIN accounts a ON a.id = r.account_id WHERE r.id = ?1",
            [report],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()?;
    Ok(row.map(|(title, text, by, app, kind)| Plan {
        connection,
        secret,
        title,
        text,
        by,
        app,
        kind,
        marker,
    }))
}

/// The preview an admin reads before the first send of a report.
pub fn preview(
    db: &Connection,
    sealer: &GitSealer,
    report: i64,
    link: &str,
    now: i64,
) -> rusqlite::Result<Option<Issue>> {
    Ok(plan(db, sealer, report, now)?.map(|p| {
        issue_for(
            &p.title,
            &p.text,
            &p.by,
            &p.app,
            &p.kind,
            p.connection.include_name,
            link,
            &p.marker,
        )
    }))
}

/// Makes the issue for a report (or finds the one a lost answer made) and
/// links it. Gives the issue's number and address.
pub async fn send(
    db: &crate::db::Db,
    sealer: &GitSealer,
    report: i64,
    link: &str,
    now: i64,
) -> Result<(i64, String), Problem> {
    if let Some((number, address, _)) = db
        .read(move |c| linked(c, report))
        .await
        .map_err(|_| Problem::NotConnected)?
    {
        return Ok((number, address));
    }
    let sealer_copy = sealer.clone();
    let planned = db
        .call(move |c| plan(c, &sealer_copy, report, now))
        .await
        .map_err(|_| Problem::NotConnected)?
        .ok_or(Problem::NotConnected)?;
    let repository = &planned.connection.repository;
    // A lost answer: is there an issue with our marker already?
    let search = format!(
        "{}/issues?state=all&type=issues&q={}",
        repo_path(repository),
        planned.marker
    );
    let found = call(repository, &planned.secret, "GET", &search, None).await?;
    let existing = if found.status == 200 {
        serde_json::from_str::<serde_json::Value>(&found.body)
            .ok()
            .and_then(|v| {
                v.as_array()?
                    .iter()
                    .find(|issue| {
                        issue
                            .get("body")
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(|body| body.contains(&planned.marker))
                    })
                    .cloned()
            })
    } else {
        None
    };
    let created = match existing {
        Some(issue) => issue,
        None => {
            let issue = issue_for(
                &planned.title,
                &planned.text,
                &planned.by,
                &planned.app,
                &planned.kind,
                planned.connection.include_name,
                link,
                &planned.marker,
            );
            let body = serde_json::json!({ "title": issue.title, "body": issue.body }).to_string();
            let made = call(
                repository,
                &planned.secret,
                "POST",
                &format!("{}/issues", repo_path(repository)),
                Some(&body),
            )
            .await?;
            if !(200..300).contains(&made.status) {
                return Err(Problem::Refused(made.status));
            }
            serde_json::from_str(&made.body).map_err(|_| Problem::BadAnswer)?
        }
    };
    let number = created
        .get("number")
        .and_then(serde_json::Value::as_i64)
        .ok_or(Problem::BadAnswer)?;
    let address = created
        .get("html_url")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_string();
    let saved_address = address.clone();
    db.call(move |c| {
        c.execute(
            "UPDATE report_issues SET issue_number = ?2, issue_address = ?3, state = 'open', synced_at = ?4
             WHERE report_id = ?1",
            params![report, number, saved_address, now],
        )
    })
    .await
    .map_err(|_| Problem::NotConnected)?;
    Ok((number, address))
}

/// Reports to send by themselves now: unlinked, made since the connection,
/// of a kind the choice covers, only while the repository is private.
pub fn automatic_candidates(db: &Connection) -> rusqlite::Result<Vec<i64>> {
    let Some(connection) = connection(db)? else {
        return Ok(Vec::new());
    };
    if connection.automatic == Auto::Off || connection.is_private != Some(true) {
        return Ok(Vec::new());
    }
    let only_problems = connection.automatic == Auto::Problems;
    db.prepare(
        "SELECT r.id FROM reports r
         WHERE NOT EXISTS (SELECT 1 FROM report_issues i WHERE i.report_id = r.id)
           AND r.created_at >= (SELECT connected_at FROM report_forge WHERE id = 1)
           AND (?1 = 0 OR r.kind = 'problem')
         ORDER BY r.id LIMIT 20",
    )?
    .query_map([only_problems], |row| row.get(0))?
    .collect()
}

/// One issue as Forgejo says it is now.
async fn issue_state(
    repository: &Repository,
    secret: &str,
    number: i64,
) -> Result<Option<String>, Problem> {
    let answer = call(
        repository,
        secret,
        "GET",
        &format!("{}/issues/{number}", repo_path(repository)),
        None,
    )
    .await?;
    match answer.status {
        200 => {
            let value: serde_json::Value =
                serde_json::from_str(&answer.body).map_err(|_| Problem::BadAnswer)?;
            Ok(value
                .get("state")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string))
        }
        404 => Ok(None),
        status => Err(Problem::Refused(status)),
    }
}

/// Keeps reports and issues in step. Gives how many changed.
pub async fn sync(db: &crate::db::Db, sealer: &GitSealer, now: i64) -> usize {
    let sealer_copy = sealer.clone();
    let Ok(Some((connection, secret))) = db
        .read(move |c| {
            Ok(connection(c)?
                .and_then(|conn| token(c, &sealer_copy).ok().flatten().map(|t| (conn, t))))
        })
        .await
    else {
        return 0;
    };
    type Linked = (i64, i64, String, bool);
    let Ok(rows): Result<Vec<Linked>, _> = db
        .read(move |c| {
            c.prepare(
                "SELECT i.report_id, i.issue_number, i.state, r.status IN ('done', 'declined')
                 FROM report_issues i JOIN reports r ON r.id = i.report_id
                 WHERE i.issue_number IS NOT NULL AND i.state != 'gone'
                   AND (r.finished_at IS NULL OR r.finished_at > ?1)",
            )?
            .query_map([now - 30 * 24 * 60 * 60], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect()
        })
        .await
    else {
        return 0;
    };
    let mut changed = 0;
    for (report, number, last, finished) in rows {
        let Ok(state) = issue_state(&connection.repository, &secret, number).await else {
            continue;
        };
        let Some(state) = state else {
            let _ = db.call(move |c| c.execute("UPDATE report_issues SET state = 'gone', synced_at = ?2 WHERE report_id = ?1", params![report, now])).await;
            continue;
        };
        let issue_closed = state == "closed";
        let before_closed = last == "closed";
        if issue_closed != before_closed {
            // The issue changed: the report follows.
            let _ = db
                .call(move |c| {
                    c.execute(
                        "UPDATE report_issues SET state = ?2, synced_at = ?3 WHERE report_id = ?1",
                        params![report, if issue_closed { "closed" } else { "open" }, now],
                    )?;
                    if issue_closed && !finished {
                        c.execute("UPDATE reports SET status = 'done', finished_at = ?2, updated_at = ?2 WHERE id = ?1", params![report, now])?;
                    } else if !issue_closed && finished {
                        c.execute("UPDATE reports SET status = 'open', finished_at = NULL, updated_at = ?2 WHERE id = ?1", params![report, now])?;
                    }
                    Ok(())
                })
                .await;
            changed += 1;
        } else if finished != issue_closed {
            // The report changed: the issue follows.
            let wanted = if finished { "closed" } else { "open" };
            let body = serde_json::json!({ "state": wanted }).to_string();
            let path = format!("{}/issues/{number}", repo_path(&connection.repository));
            if let Ok(answer) =
                call(&connection.repository, &secret, "PATCH", &path, Some(&body)).await
                && (200..300).contains(&answer.status)
            {
                let _ = db
                    .call(move |c| c.execute("UPDATE report_issues SET state = ?2, synced_at = ?3 WHERE report_id = ?1", params![report, wanted, now]))
                    .await;
                changed += 1;
            }
        }
    }
    changed
}

/// One round of the background job (every five minutes): a repository found
/// public stops automatic sending; what should go by itself is sent; issues
/// and reports are kept in step. `link_for` gives a report's address for the
/// issue.
pub async fn tick(
    db: &crate::db::Db,
    sealer: &GitSealer,
    at: i64,
    link_for: &(dyn Fn(i64) -> String + Sync),
) {
    let sealer_copy = sealer.clone();
    // Automatic sending happens only on a round where Forgejo itself just
    // said the repository is private: an error or an odd answer must not
    // fall back to the last answer kept (security review, 2026-12-14).
    let mut private_now = false;
    if let Ok(Some((conn, secret))) = db
        .read(move |c| {
            Ok(connection(c)?
                .and_then(|conn| token(c, &sealer_copy).ok().flatten().map(|t| (conn, t))))
        })
        .await
        && conn.automatic != Auto::Off
        && let Ok(private) = check(&conn.repository, &secret).await
    {
        private_now = private;
        let _ = db
            .call(move |c| {
                c.execute(
                    "UPDATE report_forge SET is_private = ?1 WHERE id = 1",
                    [private],
                )?;
                if !private {
                    c.execute("UPDATE report_forge SET automatic = 'off' WHERE id = 1", [])?;
                }
                Ok(())
            })
            .await;
    }
    if private_now && let Ok(ids) = db.read(automatic_candidates).await {
        for id in ids {
            let _ = send(db, sealer, id, &link_for(id), at).await;
        }
    }
    sync(db, sealer, at).await;
}

#[cfg(test)]
#[path = "forge_tests.rs"]
mod tests;
