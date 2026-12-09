//! The authenticator's 6-digit codes (TOTP, RFC 6238: HMAC-SHA1, 30-second
//! steps), checked by Ghostship itself (step 44b). The secret never leaves
//! this machine.

#[cfg(test)]
use ghostship_proto::totp::code_at;
pub use ghostship_proto::totp::{STEP, base32_decode};

/// Whether `typed` is the code for `now`, or the step either side (a phone
/// a little off). Compared without stopping early.
#[cfg(test)]
pub fn check(secret_base32: &str, typed: &str, now: i64) -> bool {
    matched_step(secret_base32, typed, now).is_some()
}

/// The code for `now` (tests only).
#[cfg(test)]
pub fn code_for(secret_base32: &str, now: i64) -> Option<String> {
    let secret = base32_decode(secret_base32)?;
    code_at(&secret, now.div_euclid(STEP)).map(|code| format!("{code:06}"))
}

/// Like [`check`], giving the time step the code belongs to, so a code
/// once used can be refused after (RFC 6238 §5.2, #220).
pub fn matched_step(secret_base32: &str, typed: &str, now: i64) -> Option<i64> {
    // A secret shorter than 128 bits (a hand-edited state, say) is refused
    // by the shared check: its codes could be guessed.
    let secret = base32_decode(secret_base32)?;
    let typed: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    ghostship_proto::totp::matched_step(&secret, &typed, now)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// RFC 6238, appendix B (SHA-1, the 20-byte secret "12345678901234567890").
    #[test]
    fn matches_the_rfc_test_vectors() {
        let secret = b"12345678901234567890";
        for (time, eight_digits) in [
            (59, 94_287_082u32),
            (1_111_111_109, 7_081_804),
            (1_111_111_111, 14_050_471),
            (1_234_567_890, 89_005_924),
            (2_000_000_000, 69_279_037),
        ] {
            assert_eq!(
                code_at(secret, time / 30).unwrap(),
                eight_digits % 1_000_000,
                "{time}"
            );
        }
        let base32 = ghostship_proto::totp::base32_encode(secret);
        assert_eq!(base32_decode(&base32).unwrap(), secret);
        assert!(check(&base32, "287 082", 59));
        assert!(check(&base32, "287082", 59 + 30), "one step late is fine");
        assert!(!check(&base32, "287082", 59 + 90), "three steps late isn't");
        assert!(!check(&base32, "28708", 59));
        assert!(!check(&base32, "abcdef", 59));
    }
}
