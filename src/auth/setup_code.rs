//! The one-time setup code (#497).
//!
//! A fresh Bottleship has no Admin, so whoever reaches its set-up page first
//! would become one. To stop a stranger who can reach the port (a forwarded
//! port, a shared network) from doing that, Bottleship makes a random code at
//! start, prints it in the server's log, and the set-up page and the first-run
//! restore refuse without it.
//!
//! Only the code's fingerprint is stored (settings `setup_code_fingerprint`,
//! made at `setup_code_made`). The code itself is shown in the log and by
//! `bottleship setup-code`, nowhere else. It is used up when the first Admin
//! is made, or when a restore is staged.

use std::fmt;

use rusqlite::{Connection, OptionalExtension};

use super::limits;
use super::secrets::{self, RandomUnavailable};
use super::service::{Auth, AuthError};

const FINGERPRINT_SETTING: &str = "setup_code_fingerprint";
const MADE_SETTING: &str = "setup_code_made";
/// Set (to "1") while the code is one an owner chose with
/// `BOTTLESHIP_SETUP_CODE`: only those can be guessed, so only they count
/// wrong tries.
const PRESET_SETTING: &str = "setup_code_preset";

/// No 0, O, 1, I or L, which look alike on a screen.
const LETTERS: &[u8; 31] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
/// Characters in a code Bottleship makes (about 58 bits).
pub const CODE_CHARS: usize = 12;
/// A code set with `BOTTLESHIP_SETUP_CODE` must be at least this long.
pub const MIN_PRESET_CHARS: usize = 12;

/// A setup code, shown in groups of four.
#[derive(Clone, PartialEq, Eq)]
pub struct SetupCode(String);

impl fmt::Display for SetupCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, letter) in self.0.chars().enumerate() {
            if index > 0 && index % 4 == 0 {
                f.write_str("-")?;
            }
            write!(f, "{letter}")?;
        }
        Ok(())
    }
}

// Never printed by accident (logs, assert messages).
impl fmt::Debug for SetupCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SetupCode(hidden)")
    }
}

/// `BOTTLESHIP_SETUP_CODE` is too short to be safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetupCodeTooShort;

impl fmt::Display for SetupCodeTooShort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "BOTTLESHIP_SETUP_CODE must be at least {MIN_PRESET_CHARS} characters (dashes and spaces don't count)."
        )
    }
}

impl std::error::Error for SetupCodeTooShort {}

/// Reads a typed code the forgiving way: capitals, no spaces, no dashes.
pub fn normalise(typed: &str) -> String {
    typed
        .chars()
        .filter(|letter| *letter != ' ' && *letter != '-' && !letter.is_whitespace())
        .flat_map(char::to_uppercase)
        .collect()
}

/// The code set with `BOTTLESHIP_SETUP_CODE`, if any. Too short is refused.
pub fn preset_from_env() -> Result<Option<String>, SetupCodeTooShort> {
    match std::env::var("BOTTLESHIP_SETUP_CODE") {
        Ok(text) if !text.trim().is_empty() => check_preset(&text).map(Some),
        _ => Ok(None),
    }
}

fn check_preset(text: &str) -> Result<String, SetupCodeTooShort> {
    let code = normalise(text);
    if code.chars().count() < MIN_PRESET_CHARS {
        return Err(SetupCodeTooShort);
    }
    Ok(code)
}

fn random_code() -> Result<String, RandomUnavailable> {
    // Bytes at or above the largest multiple of the alphabet's size are
    // skipped, so every letter is equally likely.
    let usable = 256 - 256 % LETTERS.len();
    let mut code = String::with_capacity(CODE_CHARS);
    while code.len() < CODE_CHARS {
        for byte in secrets::random_bytes::<32>()? {
            if usize::from(byte) < usable && code.len() < CODE_CHARS {
                code.push(char::from(LETTERS[usize::from(byte) % LETTERS.len()]));
            }
        }
    }
    Ok(code)
}

/// Why a code couldn't be made.
#[derive(Debug)]
pub enum MakeError {
    Random,
    TooShort,
    Sql(rusqlite::Error),
}

impl From<rusqlite::Error> for MakeError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

fn an_admin_exists(db: &Connection) -> rusqlite::Result<bool> {
    db.prepare("SELECT EXISTS (SELECT 1 FROM accounts WHERE role = 'admin')")?
        .query_row([], |row| row.get(0))
}

fn put(db: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    db.prepare(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET
             value = excluded.value,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
    )?
    .execute((key, value))?;
    Ok(())
}

fn stored(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.prepare("SELECT value FROM settings WHERE key = ?1")?
        .query_row([FINGERPRINT_SETTING], |row| row.get(0))
        .optional()
}

/// Makes a new code (replacing any old one) and stores its fingerprint.
/// `preset` is used instead of a random code when given.
pub fn make_new(db: &Connection, now: i64, preset: Option<&str>) -> Result<SetupCode, MakeError> {
    let code = match preset {
        Some(text) => check_preset(text).map_err(|_| MakeError::TooShort)?,
        None => random_code().map_err(|_| MakeError::Random)?,
    };
    put(
        db,
        FINGERPRINT_SETTING,
        &secrets::hex(&secrets::fingerprint(&code)),
    )?;
    put(db, MADE_SETTING, &now.to_string())?;
    if preset.is_some() {
        put(db, PRESET_SETTING, "1")?;
    } else {
        db.prepare("DELETE FROM settings WHERE key = ?1")?
            .execute([PRESET_SETTING])?;
    }
    Ok(SetupCode(code))
}

fn is_preset(db: &Connection) -> rusqlite::Result<bool> {
    Ok(db
        .prepare("SELECT value FROM settings WHERE key = ?1")?
        .query_row([PRESET_SETTING], |row| row.get::<_, String>(0))
        .optional()?
        .is_some())
}

/// Is `typed` the current code? `false` when there is none. Compared in
/// constant time.
pub fn matches(db: &Connection, typed: &str) -> rusqlite::Result<bool> {
    let Some(kept) = stored(db)? else {
        return Ok(false);
    };
    let typed = secrets::hex(&secrets::fingerprint(&normalise(typed)));
    Ok(subtle::ConstantTimeEq::ct_eq(typed.as_bytes(), kept.as_bytes()).into())
}

/// Forgets the code: it is used up.
pub fn use_up(db: &Connection) -> rusqlite::Result<()> {
    db.prepare("DELETE FROM settings WHERE key IN (?1, ?2, ?3)")?
        .execute((FINGERPRINT_SETTING, MADE_SETTING, PRESET_SETTING))?;
    Ok(())
}

/// What a typed code turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checked {
    Right,
    /// Wrong or missing. Counted only for a code the owner chose.
    Wrong,
    /// This address tried a chosen code too often; wait this many seconds.
    Wait(i64),
}

impl Auth {
    /// For a fresh install only: makes a new setup code (the old one stops
    /// working). `None` when an Admin already exists: no code is made or
    /// asked for.
    pub async fn issue_setup_code(
        &self,
        now: i64,
        preset: Option<String>,
    ) -> Result<Option<SetupCode>, AuthError> {
        self.run(move |db, _| {
            if an_admin_exists(db)? {
                return Ok(None);
            }
            match make_new(db, now, preset.as_deref()) {
                Ok(code) => Ok(Some(code)),
                Err(MakeError::Sql(error)) => Err(error.into()),
                Err(MakeError::Random | MakeError::TooShort) => Err(AuthError::Random),
            }
        })
        .await
    }

    /// Whether an Admin with two-factor exists, which going online needs.
    /// For the setup script (#513).
    pub async fn has_admin_with_two_factor(&self) -> Result<bool, AuthError> {
        self.run(|db, _| {
            Ok(db.query_row(
                "SELECT EXISTS (SELECT 1 FROM accounts
                                JOIN second_steps ON second_steps.account_id = accounts.id
                                WHERE accounts.role = 'admin'
                                  AND second_steps.confirmed_at IS NOT NULL)",
                [],
                |row| row.get(0),
            )?)
        })
        .await
    }

    /// Checks a typed code for the set-up page or the first-run restore.
    ///
    /// A code Bottleship made (about 58 bits) can't be guessed, so a wrong
    /// one counts against nobody: not the address and not the sign-in limit
    /// (which, when every visitor seems to come from one gateway address,
    /// would let a stranger keep the owner waiting). Only a code the owner
    /// chose themselves (`BOTTLESHIP_SETUP_CODE`) can be short on luck, so
    /// wrong tries at that one are counted on their own count per address
    /// ([`limits::setup_code_subject`], 5 per 15 minutes), apart from
    /// sign-ins. That count can still make the owner wait in the masked-address
    /// case; they are told to wait, and `bottleship unblock all` lifts it.
    pub async fn check_setup_code(
        &self,
        typed: &str,
        from: std::net::IpAddr,
        now: i64,
    ) -> Result<Checked, AuthError> {
        let typed = typed.to_string();
        self.run(move |db, _| {
            let preset = is_preset(db)?;
            let subject = limits::setup_code_subject(from);
            if preset
                && let Some(wait) =
                    limits::wait_needed(db, &subject, limits::limits().per_address, now)?
            {
                return Ok(Checked::Wait(wait));
            }
            if matches(db, &typed)? {
                return Ok(Checked::Right);
            }
            if preset {
                limits::record_failure(db, &subject, now)?;
            }
            Ok(Checked::Wrong)
        })
        .await
    }

    /// The code is used up (a restore was staged).
    pub async fn use_up_setup_code(&self) -> Result<(), AuthError> {
        self.run(|db, _| Ok(use_up(db)?)).await
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE settings (
                key TEXT PRIMARY KEY NOT NULL,
                value TEXT NOT NULL,
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
            ) STRICT;",
        )
        .unwrap();
        db
    }

    #[test]
    fn made_code_matches_and_old_one_does_not() {
        let db = db();
        let first = make_new(&db, 1, None).unwrap();
        let second = make_new(&db, 2, None).unwrap();
        assert!(!matches(&db, &first.to_string()).unwrap());
        assert!(matches(&db, &second.to_string()).unwrap());
    }

    #[test]
    fn typing_is_forgiving() {
        let db = db();
        make_new(&db, 1, Some("ABCD-EFGH-JKMN")).unwrap();
        assert!(matches(&db, "abcd efgh-jkmn").unwrap());
        assert!(matches(&db, "ABCDEFGHJKMN").unwrap());
        assert!(matches(&db, "  abcd-efgh-jkmn ").unwrap());
        assert!(!matches(&db, "abcd-efgh-jkmp").unwrap());
        assert!(!matches(&db, "").unwrap());
    }

    #[test]
    fn nothing_stored_matches_nothing() {
        let db = db();
        assert!(!matches(&db, "").unwrap());
        assert!(!matches(&db, "ABCD-EFGH-JKMN").unwrap());
    }

    #[test]
    fn used_up_code_matches_nothing() {
        let db = db();
        let code = make_new(&db, 1, None).unwrap();
        use_up(&db).unwrap();
        assert!(!matches(&db, &code.to_string()).unwrap());
        let left: i64 = db
            .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn only_the_fingerprint_is_stored() {
        let db = db();
        let code = make_new(&db, 1, None).unwrap();
        let shown = code.to_string();
        let plain = normalise(&shown);
        let value: String = db
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [FINGERPRINT_SETTING],
                |row| row.get(0),
            )
            .unwrap();
        assert_ne!(value, shown);
        assert_ne!(value, plain);
        assert!(!value.contains(&plain));
        let all: Vec<String> = db
            .prepare("SELECT value FROM settings")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(all.iter().all(|value| !value.contains(&plain)));
    }

    #[test]
    fn alphabet_has_no_lookalikes() {
        for _ in 0..1000 {
            let shown = random_code_shown();
            assert_eq!(shown.len(), 14, "{shown}");
            assert_eq!(shown.matches('-').count(), 2);
            assert!(
                !shown.contains(['0', 'O', '1', 'I', 'L']),
                "lookalike in {shown}"
            );
        }
    }

    fn random_code_shown() -> String {
        SetupCode(random_code().unwrap()).to_string()
    }

    #[test]
    fn short_preset_is_refused() {
        let db = db();
        assert!(matches!(
            make_new(&db, 1, Some("ABC-123")),
            Err(MakeError::TooShort)
        ));
        assert_eq!(check_preset("ABC-123"), Err(SetupCodeTooShort));
        assert_eq!(check_preset("abcd efgh jkmn").unwrap(), "ABCDEFGHJKMN");
    }

    #[test]
    fn the_code_is_not_in_debug_output() {
        let code = SetupCode("ABCDEFGHJKMN".to_string());
        assert!(!format!("{code:?}").contains("ABCD"));
    }
}
