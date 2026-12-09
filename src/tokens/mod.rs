//! Admin tokens for scripts (step 34, `f18`).
//!
//! An admin with two-factor makes a token with one power over one target
//! (for now: uploading new versions of one site). It is shown once and
//! stored only as its SHA-256. It is accepted only in the
//! `Authorization: Bearer` header, can be revoked, may expire, and every use
//! is logged under the admin who made it. A token is not a session: it can't
//! sign in or open any page.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};
use sha2::Digest;

/// What the activity log calls these.
pub const LOG_SUBJECT: &str = "admin token";

/// The command a CI job runs, for the Tokens page and the guide. `base` is
/// Bottleship's address with its scheme.
pub fn curl_example(base: &str, site: &str) -> String {
    format!(
        "curl --fail -H \"Authorization: Bearer $BOTTLESHIP_TOKEN\" \\\n     --data-binary @site.zip {base}/api/sites/{site}/upload"
    )
}

/// Every site, by address, for choosing one.
pub fn sites(db: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare("SELECT id, address FROM sites ORDER BY address")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// A site's number by its address.
pub fn site_by_address(db: &Connection, address: &str) -> rusqlite::Result<Option<i64>> {
    db.prepare("SELECT id FROM sites WHERE address = ?1")?
        .query_row([address], |row| row.get(0))
        .optional()
}

/// The activity log's words for a new token.
pub fn log_words(name: &str, address: &str) -> String {
    [name, " → ", address].concat()
}

/// Who an upload with a token is by (also: a power's words and its target).
pub fn uploader_label(word: &str, name: &str) -> String {
    [word, " ", name].concat()
}

/// The `WWW-Authenticate` answer, and plain text's type.
pub const CHALLENGE: &str = "Bearer";
pub const PLAIN_TEXT: &str = "text/plain; charset=utf-8";

/// Every token starts with this, so a leaked one is easy to recognise (and
/// for secret scanners to find).
pub const PREFIX: &str = "bst_";
pub const NAME_MAX: usize = 60;
/// The most tokens kept (revoked ones included).
pub const MOST: i64 = 200;

/// What a token may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    /// Upload new versions of one site (`site_id`).
    SiteUpload,
    /// A program using Bottleship's API (step 35): its powers are its
    /// capability grants (`crate::capabilities`, holder `Token`).
    Program,
}

impl Power {
    pub fn key(self) -> &'static str {
        match self {
            Self::SiteUpload => "site_upload",
            Self::Program => "program",
        }
    }
}

/// A token as the admin's list shows it (never the token itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenInfo {
    pub id: i64,
    pub name: String,
    /// `None` for a program's token.
    pub site_id: Option<i64>,
    pub site_address: Option<String>,
    pub events_url: Option<String>,
    pub last_event_at: Option<i64>,
    pub last_event_result: Option<String>,
    pub made_by: Option<String>,
    pub made_at: i64,
    pub expires_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub last_used_at: Option<i64>,
    pub last_used_from: Option<String>,
}

/// Who a checked token speaks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bearer {
    pub token_id: i64,
    pub name: String,
    /// The admin who made it (logged as the one acting).
    pub made_by: Option<i64>,
    pub site_id: i64,
}

/// Why a token was refused. Each answers the caller the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenRefused {
    /// No `Authorization: Bearer` header, or not a Bottleship token.
    Missing,
    /// No such token, or revoked, or expired.
    Unknown,
    /// A real token, but not for this.
    NotAllowed,
}

fn hash(token: &str) -> Vec<u8> {
    sha2::Sha256::digest(token.as_bytes()).to_vec()
}

/// A new token's text: the prefix and 32 random bytes.
pub fn new_token() -> Option<String> {
    use base64::Engine;
    let bytes = crate::auth::random_bytes::<32>().ok()?;
    Some(
        [
            PREFIX,
            &base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes),
        ]
        .concat(),
    )
}

/// The token in a request's headers: `Authorization: Bearer bst_…` only.
pub fn from_headers(headers: &axum::http::HeaderMap) -> Option<String> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let (scheme, token) = value.trim().split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer")
        && token.starts_with(PREFIX)
        && token.len() <= 100
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then(|| token.to_string())
}

/// Stores a new token. Gives its text, shown once.
pub fn make(
    db: &Connection,
    name: &str,
    power: Power,
    site_id: Option<i64>,
    made_by: i64,
    expires_at: Option<i64>,
    now: i64,
) -> rusqlite::Result<Option<(i64, String)>> {
    let Some(token) = new_token() else {
        return Ok(None);
    };
    let count: i64 = db.query_row("SELECT COUNT(*) FROM admin_tokens", [], |row| row.get(0))?;
    if count >= MOST {
        return Ok(None);
    }
    db.execute(
        "INSERT INTO admin_tokens (name, hash, power, site_id, made_by, made_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        (
            name,
            hash(&token),
            power.key(),
            site_id,
            made_by,
            now,
            expires_at,
        ),
    )?;
    Ok(Some((db.last_insert_rowid(), token)))
}

/// The API's answers (machine-readable, in `{"error": …}`).
pub const API_NO_TOKEN: &str = "no_token: send Authorization: Bearer bst_… with a program's token that hasn't been revoked or run out";
pub const API_NOT_GRANTED: &str = "not_granted: this token may not do that";
pub const API_TOO_MANY: &str = "too_many_wrong_tokens: wait 15 minutes";
pub const API_TRY_LATER: &str = "try_later";
pub const API_BAD_BODY: &str = "bad_body: send {\"values\": {\"field\": \"text\"}}";
pub const JSON_TYPE: &str = "application/json";
/// How the activity log marks a change a program made with its token.
pub const API_LOG_LABEL: &str = "by a program's token";
/// An app connection's kind.
pub const CONNECTION_KIND: &str = "SELECT kind FROM app_connections WHERE id = ?1";

/// A refused change, for the API's answer.
pub fn refusal_text(debug: &str) -> String {
    ["refused: ", debug].concat()
}

/// The sealing purpose of a program's events secret (sealed with the Git
/// sealer, tied to the token's number and this purpose).
pub const EVENTS_SECRET: &str = "token-events";

/// A grant as a form's checkbox value: `capability:target`.
pub fn grant_value(grant: &crate::capabilities::Grant) -> String {
    [grant.capability.key(), ":", grant.target.as_str()].concat()
}

/// Reads a checkbox value back. Only the capabilities a token may get.
pub fn grant_from_value(value: &str) -> Option<crate::capabilities::Grant> {
    use crate::capabilities::{Capability, Grant};
    let (capability, target) = value.split_once(':')?;
    let capability = Capability::ALL
        .into_iter()
        .find(|known| known.key() == capability)?;
    let allowed = matches!(
        capability,
        Capability::AskApp
            | Capability::ReadCollection
            | Capability::WriteCollection
            | Capability::HearEvents
    );
    // Suricata's alerts are never a program's to hear (step 50b).
    let admins_only = capability == Capability::HearEvents
        && crate::events::EventKind::from_key(target).is_some_and(|kind| kind.is_admins_only());
    (allowed && !admins_only && !target.is_empty() && target.len() <= 64)
        .then(|| Grant::new(capability, target))
}

/// Where a program's events may go: an `https://` address, or `http://` only
/// on the home network (a private or local address, or a local name), so
/// usernames never cross the internet unencrypted (review, 2026-11-18).
pub fn events_url_ok(url: &str) -> bool {
    let Some(address) = crate::fetch::AppAddress::parse_connection(url) else {
        return false;
    };
    url.len() <= 300 && (address.secure || local_host(&address.host))
}

/// A host that is on the home network by its look: a private, loopback,
/// unique-local or shared (CGNAT) address, or a name with no dot or ending
/// in `.lan`, `.local`, `.home.arpa` or `.internal`.
pub fn local_host(host: &str) -> bool {
    ghostship_proto::home_host(host)
}

/// The activity log's words for a new program token: its powers and where
/// its events go.
pub fn program_log_words(name: &str, grants: &[crate::capabilities::Grant], url: &str) -> String {
    let powers: Vec<String> = grants.iter().map(grant_value).collect();
    let mut words = [name, ": ", &powers.join(", ")].concat();
    if !url.is_empty() {
        words.push_str(" → ");
        words.push_str(url);
    }
    words
}

/// A collection change refused, in stable words for the API.
pub fn collection_refusal(refused: &crate::collections::CollectionRefused) -> String {
    use crate::collections::CollectionRefused;
    match refused {
        CollectionRefused::Value(key, _) => ["value_invalid:", key.as_str()].concat(),
        CollectionRefused::TooManyRows => "too_many_rows".to_string(),
        _ => "refused".to_string(),
    }
}

/// A program's token, checked (step 35).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub token_id: i64,
    pub name: String,
    /// The admin who made it: changes are logged under them.
    pub made_by: i64,
}

/// Looks up a program's token without recording its use: known, not revoked
/// or run out, its maker still an admin. Safe on a read-only connection.
pub fn lookup_program(db: &Connection, token: &str, now: i64) -> rusqlite::Result<Option<Program>> {
    let found: Option<(i64, String, i64)> = db
        .prepare(
            "SELECT t.id, t.name, t.made_by
             FROM admin_tokens t JOIN accounts a ON a.id = t.made_by
             WHERE t.hash = ?1 AND t.power = 'program' AND a.role = 'admin'
               AND t.revoked_at IS NULL AND (t.expires_at IS NULL OR t.expires_at > ?2)",
        )?
        .query_row((hash(token), now), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?;
    Ok(found.map(|(token_id, name, made_by)| Program {
        token_id,
        name,
        made_by,
    }))
}

fn note_use(db: &Connection, token_id: i64, from: IpAddr, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE admin_tokens SET last_used_at = ?1, last_used_from = ?2 WHERE id = ?3",
        (now, crate::auth::counted_address(from), token_id),
    )?;
    Ok(())
}

/// Checks a program's token: known, not revoked or run out, its maker still
/// an admin. Notes its use. Its powers are checked per request with
/// `crate::capabilities::allowed`.
pub fn check_program(
    db: &Connection,
    token: &str,
    from: IpAddr,
    now: i64,
) -> rusqlite::Result<Option<Program>> {
    let Some(program) = lookup_program(db, token, now)? else {
        return Ok(None);
    };
    note_use(db, program.token_id, from, now)?;
    Ok(Some(program))
}

/// Sets where a program's events go, and the sealed secret they are signed
/// with.
pub fn set_events(
    db: &Connection,
    token_id: i64,
    url: &str,
    sealed_secret: &[u8],
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE admin_tokens SET events_url = ?1, events_secret = ?2 WHERE id = ?3",
        (url, sealed_secret, token_id),
    )?;
    Ok(())
}

/// Programs that hear events: live tokens with an address, and their sealed
/// secrets.
pub fn listeners(db: &Connection, now: i64) -> rusqlite::Result<Vec<(i64, String, Vec<u8>)>> {
    db.prepare(
        "SELECT t.id, t.events_url, t.events_secret
         FROM admin_tokens t JOIN accounts a ON a.id = t.made_by
         WHERE t.power = 'program' AND a.role = 'admin' AND t.revoked_at IS NULL
           AND (t.expires_at IS NULL OR t.expires_at > ?1)
           AND t.events_url IS NOT NULL AND t.events_secret IS NOT NULL",
    )?
    .query_map([now], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
    .collect()
}

/// Notes how sending an event to a program went.
pub fn note_event(db: &Connection, token_id: i64, result: &str, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE admin_tokens SET last_event_at = ?1, last_event_result = ?2 WHERE id = ?3",
        (now, result, token_id),
    )?;
    Ok(())
}

/// Looks up a token for `power` over `site_id` without recording its use.
/// The lookup is by the token's SHA-256, so nothing is compared character by
/// character. Safe on a read-only connection.
pub fn lookup(
    db: &Connection,
    token: &str,
    power: Power,
    site_id: i64,
    now: i64,
) -> rusqlite::Result<Result<Bearer, TokenRefused>> {
    #[allow(clippy::type_complexity)]
    let found: Option<(
        i64,
        String,
        String,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
    )> = db
        .prepare(
            // Only while its maker is still an admin (review, 2026-11-18):
            // a demoted or deleted admin's tokens stop working.
            "SELECT t.id, t.name, t.power, t.site_id, t.made_by, t.expires_at, t.revoked_at
             FROM admin_tokens t JOIN accounts a ON a.id = t.made_by
             WHERE t.hash = ?1 AND a.role = 'admin'",
        )?
        .query_row([hash(token)], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        })
        .optional()?;
    let Some((id, name, granted, target, made_by, expires_at, revoked_at)) = found else {
        return Ok(Err(TokenRefused::Unknown));
    };
    if revoked_at.is_some() || expires_at.is_some_and(|at| at <= now) {
        return Ok(Err(TokenRefused::Unknown));
    }
    if granted != power.key() || target != Some(site_id) {
        return Ok(Err(TokenRefused::NotAllowed));
    }
    Ok(Ok(Bearer {
        token_id: id,
        name,
        made_by,
        site_id,
    }))
}

/// Checks a token for `power` over `site_id`, and notes its use. The lookup
/// is by the token's SHA-256, so nothing is compared character by character.
pub fn check(
    db: &Connection,
    token: &str,
    power: Power,
    site_id: i64,
    from: IpAddr,
    now: i64,
) -> rusqlite::Result<Result<Bearer, TokenRefused>> {
    match lookup(db, token, power, site_id, now)? {
        Ok(bearer) => {
            note_use(db, bearer.token_id, from, now)?;
            Ok(Ok(bearer))
        }
        Err(refused) => Ok(Err(refused)),
    }
}

/// Wrong tokens from one address (IPv6: one /64): ten in 15 minutes stop
/// that address trying for the rest of the window. Counted apart from wrong
/// passwords, so they never stop anyone signing in.
pub const GUESSES: crate::auth::Limit = crate::auth::Limit {
    tries: 10,
    within_seconds: 15 * 60,
};

fn guess_subject(from: IpAddr) -> String {
    ["token-address:", &crate::auth::counted_address(from)].concat()
}

/// Whether this address must wait before trying a token again.
pub fn must_wait(db: &Connection, from: IpAddr, now: i64) -> rusqlite::Result<bool> {
    Ok(crate::auth::wait_needed(db, &guess_subject(from), GUESSES, now)?.is_some())
}

/// Counts a wrong token against its address.
pub fn wrong_guess(db: &Connection, from: IpAddr, now: i64) -> rusqlite::Result<()> {
    crate::auth::record_failure(db, &guess_subject(from), now)
}

/// Whether a token is still good for `site_id` now: checked again inside
/// the transaction that stores an upload, so a token revoked (or a site
/// replaced) during a long upload doesn't count.
pub fn still_good(
    db: &Connection,
    token_id: i64,
    site_id: i64,
    now: i64,
) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM admin_tokens t JOIN accounts a ON a.id = t.made_by
             WHERE t.id = ?1 AND t.site_id = ?2 AND t.revoked_at IS NULL
               AND (t.expires_at IS NULL OR t.expires_at > ?3) AND a.role = 'admin')",
        (token_id, site_id, now),
        |row| row.get(0),
    )
}

/// Revokes a token. Gives its name, if it was there and not yet revoked.
pub fn revoke(db: &Connection, id: i64, now: i64) -> rusqlite::Result<Option<String>> {
    let name: Option<String> = db
        .prepare("SELECT name FROM admin_tokens WHERE id = ?1 AND revoked_at IS NULL")?
        .query_row([id], |row| row.get(0))
        .optional()?;
    if name.is_some() {
        db.execute(
            "UPDATE admin_tokens SET revoked_at = ?1 WHERE id = ?2",
            (now, id),
        )?;
    }
    Ok(name)
}

/// When someone other than the Admin is about to revoke a token the Admin
/// made: that someone's username (the Admin is then told).
pub fn admins_token_revoked_by(
    db: &Connection,
    id: i64,
    by: crate::auth::AccountId,
) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT me.username FROM admin_tokens t
           JOIN accounts a ON a.id = t.made_by
           JOIN accounts me ON me.id = ?2
          WHERE t.id = ?1 AND a.owner = 1 AND a.id != me.id",
        (id, by.get()),
        |row| row.get(0),
    )
    .optional()
}

/// The notice for the Admin: which Co-Admin made which token (#128).
pub fn made_subject(by: &str, token: &str) -> String {
    format!("{by} made the token \u{201c}{token}\u{201d}")
}

/// The notice for the Admin: who revoked which of their tokens.
pub fn revoked_subject(by: &str, token: &str) -> String {
    format!("{by} revoked the Admin's token \u{201c}{token}\u{201d}")
}

/// Every token, newest first.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<TokenInfo>> {
    db.prepare(
        "SELECT t.id, t.name, t.site_id, s.address, a.username, t.made_at, t.expires_at,
                t.revoked_at, t.last_used_at, t.last_used_from, t.events_url, t.last_event_at,
                t.last_event_result
         FROM admin_tokens t LEFT JOIN sites s ON s.id = t.site_id
         LEFT JOIN accounts a ON a.id = t.made_by
         ORDER BY t.made_at DESC, t.id DESC",
    )?
    .query_map([], |row| {
        Ok(TokenInfo {
            id: row.get(0)?,
            name: row.get(1)?,
            site_id: row.get(2)?,
            site_address: row.get(3)?,
            made_by: row.get(4)?,
            made_at: row.get(5)?,
            expires_at: row.get(6)?,
            revoked_at: row.get(7)?,
            last_used_at: row.get(8)?,
            last_used_from: row.get(9)?,
            events_url: row.get(10)?,
            last_event_at: row.get(11)?,
            last_event_result: row.get(12)?,
        })
    })?
    .collect()
}

/// Whether a token's name is fine: 1–60 characters, no control characters.
pub fn name_ok(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && name.chars().count() <= NAME_MAX && !name.chars().any(char::is_control)
}

#[cfg(test)]
mod local_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn plain_http_events_go_only_to_the_home_network() {
        assert!(events_url_ok("https://my-vps.example:8080/hook"));
        assert!(!events_url_ok("http://my-vps.example:8080/hook"));
        for local in [
            "http://192.168.1.5:8080/x",
            "http://tablet.lan/x",
            "http://tablet:8080/",
            "http://[fd00::5]/x",
            "http://100.64.0.9/x",
        ] {
            assert!(events_url_ok(local), "{local}");
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use axum::http::HeaderMap;

    #[test]
    fn a_token_is_long_random_and_recognisable() {
        let one = new_token().unwrap();
        assert!(one.starts_with(PREFIX));
        assert_eq!(one.len(), PREFIX.len() + 43);
        assert_ne!(one, new_token().unwrap());
    }

    #[test]
    fn a_token_is_read_only_from_the_bearer_header() {
        let token = new_token().unwrap();
        let mut headers = HeaderMap::new();
        assert_eq!(from_headers(&headers), None);
        headers.insert("authorization", format!("Bearer {token}").parse().unwrap());
        assert_eq!(from_headers(&headers), Some(token.clone()));
        headers.insert("authorization", format!("Basic {token}").parse().unwrap());
        assert_eq!(from_headers(&headers), None);
        headers.insert("authorization", "Bearer abc".parse().unwrap());
        assert_eq!(from_headers(&headers), None);
        headers.insert("authorization", "Bearer bst_a%0d".parse().unwrap());
        assert_eq!(from_headers(&headers), None);
    }
}
