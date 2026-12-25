//! A password for an account on a host, as the hash Linux keeps (0.0.6):
//! SHA-512-crypt, which every Linux takes. Hashed here, so the password
//! itself never leaves Bottleship.

use sha_crypt::{Algorithm, Params, PasswordHasher, ShaCrypt};

/// Shortest and longest password taken.
pub const SHORTEST: usize = 8;
pub const LONGEST: usize = 256;
/// Many more than the usual 5000, and still a moment to sign in.
const ROUNDS: u32 = 100_000;

pub fn password_ok(password: &str) -> bool {
    (SHORTEST..=LONGEST).contains(&password.len()) && !password.chars().any(char::is_control)
}

/// Takes a tenth of a second or so: not on the web's own threads.
pub fn hash(password: &str) -> Option<String> {
    let salt = crate::auth::random_bytes::<12>().ok()?;
    let hasher = ShaCrypt::new(Algorithm::Sha512Crypt, Params::new(ROUNDS).ok()?);
    let made = hasher
        .hash_password_with_salt(password.as_bytes(), &salt)
        .ok()?;
    Some(made.as_str().to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_is_one_the_host_takes_and_never_twice_the_same() {
        let (one, two) = (
            hash("a good password").unwrap(),
            hash("a good password").unwrap(),
        );
        assert!(ghostship_proto::host_changes::hash_ok(&one), "{one}");
        assert!(one.starts_with("$6$rounds=100000$"));
        assert_ne!(one, two);
        assert!(password_ok("a good password"));
        assert!(!password_ok("short") && !password_ok("with\na line"));
    }
}
