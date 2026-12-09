//! Storing and checking passwords (f40).
//!
//! Passwords are never stored. What is stored is an Argon2id hash: slow on
//! purpose, different for every account, and one-way.

use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};

use super::secrets::{RandomUnavailable, random_bytes};

/// Shortest password Bottleship accepts. 8 was chosen (2026-11-12). That is the usual
/// floor, and two-factor is required for every admin once Bottleship is online.
pub const MIN_PASSWORD_CHARS: usize = 8;
/// Longest password Bottleship accepts, in bytes. Hashing is slow by design, so
/// without a cap a huge "password" would be a cheap way to tie Bottleship up.
pub const MAX_PASSWORD_BYTES: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordRefused {
    TooShort,
    TooLong,
    SameAsUsername,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashError {
    Random,
    Hashing,
}

impl From<RandomUnavailable> for HashError {
    fn from(_: RandomUnavailable) -> Self {
        Self::Random
    }
}

/// Bottleship's rules for a new password. Length is what matters; there are no
/// "must contain a symbol" rules, which push people towards worse passwords.
pub fn check_new_password(username: &str, password: &str) -> Result<(), PasswordRefused> {
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(PasswordRefused::TooLong);
    }
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(PasswordRefused::TooShort);
    }
    if password.to_lowercase() == username.trim().to_lowercase() {
        return Err(PasswordRefused::SameAsUsername);
    }
    Ok(())
}

fn hasher() -> Argon2<'static> {
    // Argon2id with the library's defaults (19 MiB of memory, 2 passes),
    // which is the current OWASP baseline. Stated here so a library update
    // can't change it silently. Old hashes keep working: each stored hash
    // records the settings it was made with.
    Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::DEFAULT)
}

/// Turns a password into the text stored in the database.
pub fn hash_password(password: &str) -> Result<String, HashError> {
    let salt = random_bytes::<16>()?;
    hasher()
        .hash_password_with_salt(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| HashError::Hashing)
}

/// Does `typed` match the stored hash? Slow by design (run it off the main
/// thread). A damaged stored hash counts as "no".
pub fn password_matches(stored_hash: &str, typed: &str) -> bool {
    if typed.len() > MAX_PASSWORD_BYTES {
        return false;
    }
    hasher()
        .verify_password(typed.as_bytes(), stored_hash)
        .is_ok()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_password_matches_only_itself() {
        let stored = hash_password("correct horse battery").unwrap();
        assert!(stored.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
        assert!(password_matches(&stored, "correct horse battery"));
        assert!(!password_matches(&stored, "correct horse batterY"));
        assert!(!password_matches(&stored, ""));
    }

    #[test]
    fn the_same_password_is_stored_differently_each_time() {
        assert_ne!(
            hash_password("correct horse battery").unwrap(),
            hash_password("correct horse battery").unwrap()
        );
    }

    #[test]
    fn a_damaged_stored_hash_matches_nothing() {
        assert!(!password_matches("", "anything at all"));
        assert!(!password_matches("not a hash", "anything at all"));
    }

    #[test]
    fn new_passwords_follow_the_rules() {
        assert_eq!(
            check_new_password("sam", "short"),
            Err(PasswordRefused::TooShort)
        );
        assert_eq!(check_new_password("sam", "twelve chars"), Ok(()));
        // Counted in characters, not bytes: 12 accented letters are enough.
        assert_eq!(check_new_password("sam", "éééééééééééé"), Ok(()));
        assert_eq!(
            check_new_password("sam", &"x".repeat(MAX_PASSWORD_BYTES + 1)),
            Err(PasswordRefused::TooLong)
        );
        assert_eq!(
            check_new_password("Samantha-Jones", "samantha-jones"),
            Err(PasswordRefused::SameAsUsername)
        );
    }

    #[test]
    fn an_over_long_typed_password_is_refused_without_hashing() {
        let stored = hash_password("correct horse battery").unwrap();
        assert!(!password_matches(
            &stored,
            &"x".repeat(MAX_PASSWORD_BYTES + 1)
        ));
    }
}
