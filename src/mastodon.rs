//! Posting an announcement on Mastodon too (#525, part 3).
//!
//! Off every time: an admin ticks "Also post to Mastodon" for that
//! announcement. The key is one made for posting only (`write:statuses`),
//! sealed like other keys, and never shown again. Only public posts go out:
//! an announcement only some people can see is never posted. A retry carries
//! the same `Idempotency-Key`, so the server never posts it twice.

use rusqlite::{Connection, OptionalExtension};

use crate::auth::GitSealer;
use crate::fetch::{self, AppAddress, Request};

/// What the sealed key is bound to.
const SEALED: &str = "mastodon-poster";
/// Mastodon's own limit is 500; a little room is left.
pub const MAX_POST_CHARS: usize = 480;

/// Where to post, opened.
#[derive(Clone, PartialEq, Eq)]
pub struct Poster {
    pub base: String,
    pub token: String,
}

impl std::fmt::Debug for Poster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Poster({}, key hidden)", self.base)
    }
}

/// An address as typed: `https://mastodon.example.org` (plain http only for
/// a server at home). Gives the address without a trailing slash.
pub fn clean_address(typed: &str) -> Option<String> {
    let base = typed.trim().trim_end_matches('/');
    let address = AppAddress::parse_connection(base)?;
    // A server, not a page on one.
    // A key never crosses the internet unencrypted.
    (address.base.is_empty() && (address.secure || crate::tokens::local_host(&address.host)))
        .then(|| base.to_string())
}

/// Saves the server and the posting key.
pub fn save(
    db: &Connection,
    sealer: &GitSealer,
    base: &str,
    token: &str,
    now: i64,
) -> rusqlite::Result<bool> {
    let Ok(sealed) = sealer.seal(1, SEALED, token) else {
        return Ok(false);
    };
    db.execute(
        "INSERT INTO mastodon_poster (id, shown, sealed, made_at) VALUES (1, ?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET shown = ?1, sealed = ?2, made_at = ?3",
        (base, sealed, now),
    )?;
    Ok(true)
}

/// Forgets the server and key.
pub fn remove(db: &Connection) -> rusqlite::Result<()> {
    db.execute("DELETE FROM mastodon_poster", [])?;
    Ok(())
}

/// The saved server's address, if any (never the key).
pub fn shown(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT shown FROM mastodon_poster WHERE id = 1",
        [],
        |row| row.get(0),
    )
    .optional()
}

/// The saved server and key, opened.
pub fn opened(db: &Connection, sealer: &GitSealer) -> rusqlite::Result<Option<Poster>> {
    let found: Option<(String, Vec<u8>)> = db
        .query_row(
            "SELECT shown, sealed FROM mastodon_poster WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(found.and_then(|(base, sealed)| {
        sealer
            .open(1, SEALED, &sealed)
            .map(|token| Poster { base, token })
    }))
}

/// Why a post didn't go, in a few words a person can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// The key was refused, or can't post.
    Key,
    /// Mastodon said to slow down.
    SlowDown,
    /// The words are too long for Mastodon.
    TooLong,
    /// The server didn't answer.
    Unreachable,
    /// Anything else.
    Other,
}

impl Trouble {
    pub fn code(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::SlowDown => "slow",
            Self::TooLong => "long",
            Self::Unreachable => "down",
            Self::Other => "other",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        [
            Self::Key,
            Self::SlowDown,
            Self::TooLong,
            Self::Unreachable,
            Self::Other,
        ]
        .into_iter()
        .find(|trouble| trouble.code() == code)
    }
}

/// What makes a retry the same post, and no other notice. The number alone
/// isn't enough: a deleted notice's number is given to the next one, and
/// Mastodon would answer with the old post instead of making a new one.
pub fn once(number: i64, made_at: i64) -> String {
    [number.to_string(), made_at.to_string()].join("-")
}

/// Posts `words` publicly. `once` is what makes a retry the same post
/// ([`once`]). Gives the post's address, or what went wrong.
pub async fn post(poster: &Poster, words: &str, once: &str) -> Result<String, Trouble> {
    if words.chars().count() > MAX_POST_CHARS {
        return Err(Trouble::TooLong);
    }
    let address = AppAddress::parse_connection(&poster.base).ok_or(Trouble::Other)?;
    let bearer = ["Bearer ", poster.token.as_str()].concat();
    let key = ["bottleship-announcement-", once].concat();
    let headers = [
        ("Authorization", bearer.as_str()),
        ("Idempotency-Key", key.as_str()),
    ];
    let form = [
        "visibility=public&status=",
        &crate::web::form::percent_encode(words),
    ]
    .concat();
    let mut trouble = Trouble::Other;
    for attempt in 0..2u64 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
        let request = Request {
            method: "POST",
            path: "/api/v1/statuses",
            headers: &headers,
            json: None,
            form: Some(form.as_str()),
        };
        match fetch::send(&address, &request).await {
            Ok(answer) if (200..300).contains(&answer.status) => {
                let url = serde_json::from_str::<serde_json::Value>(&answer.body)
                    .ok()
                    .and_then(|json| json.get("url")?.as_str().map(str::to_string))
                    .unwrap_or_default();
                return Ok(url);
            }
            // A refused key, or one that may not post, won't change.
            Ok(answer) if matches!(answer.status, 401 | 403) => return Err(Trouble::Key),
            Ok(answer) if answer.status == 422 => return Err(Trouble::Other),
            Ok(answer) if answer.status == 429 => trouble = Trouble::SlowDown,
            // What the proxy in front of a stopped Mastodon answers: the
            // server itself didn't.
            Ok(answer) if matches!(answer.status, 502..=504) => trouble = Trouble::Unreachable,
            Ok(_) => trouble = Trouble::Other,
            Err(_) => trouble = Trouble::Unreachable,
        }
    }
    Err(trouble)
}

pub mod words;

#[cfg(test)]
mod tests;
