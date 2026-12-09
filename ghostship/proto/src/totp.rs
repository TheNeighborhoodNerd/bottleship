//! The one TOTP core Bottleship and Ghostship share (RFC 6238: HMAC-SHA1,
//! six digits, 30-second steps), and the one base32 (RFC 4648) for the
//! secrets authenticator apps take (#340).
//!
//! Reuse rules (a code once used is refused) stay with each program: this
//! module only says which step a typed code belongs to.

use std::sync::LazyLock;

use data_encoding::{BASE32_NOPAD, Encoding, Specification};

/// Seconds in one time step.
pub const STEP: i64 = 30;

/// A secret shorter than 128 bits is refused when checking: its codes could
/// be guessed.
pub const MIN_SECRET_LEN: usize = 16;

/// RFC 4648 base32, no padding: how authenticator apps want a secret typed.
pub fn base32_encode(bytes: &[u8]) -> String {
    BASE32_NOPAD.encode(bytes)
}

/// The same alphabet, read back leniently: capitals or lowercase, `=`
/// padding anywhere ignored, and leftover bits in the last letter ignored.
/// Spaces and any other character are refused.
pub fn base32_decode(text: &str) -> Option<Vec<u8>> {
    // Leftover bits in the last letter are not checked (as authenticator
    // apps and the old decoders did).
    static LENIENT: LazyLock<Option<Encoding>> = LazyLock::new(|| {
        let mut spec = Specification::new();
        spec.symbols.push_str("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567");
        spec.check_trailing_bits = false;
        spec.encoding().ok()
    });
    let mut letters: Vec<u8> = Vec::with_capacity(text.len());
    for byte in text.bytes().filter(|byte| *byte != b'=') {
        let upper = byte.to_ascii_uppercase();
        if !matches!(upper, b'A'..=b'Z' | b'2'..=b'7') {
            return None;
        }
        letters.push(upper);
    }
    // A last single letter (1, 3 or 6 more than a multiple of 8) carries no
    // whole byte of its own: dropped, as the old decoders dropped it.
    if matches!(letters.len() % 8, 1 | 3 | 6) {
        letters.pop();
    }
    LENIENT.as_ref()?.decode(&letters).ok()
}

/// The six-digit code for one time step (not for steps before 1970), from
/// the `totp-rs` crate (#331).
pub fn code_at(secret: &[u8], step: i64) -> Option<u32> {
    let seconds = u64::try_from(STEP).ok()?;
    let time = u64::try_from(step).ok()?.checked_mul(seconds)?;
    // Our own steps and digits, as every authenticator app expects. Not
    // `build()`: a too-short secret is refused where codes are checked.
    let totp = totp_rs::Builder::new()
        .with_algorithm(totp_rs::Algorithm::SHA1)
        .with_digits(6)
        .with_step_duration(seconds)
        .with_secret(secret.to_vec())
        .build_noncompliant();
    totp.generate(time).to_string().parse().ok()
}

/// The step `typed` (exactly six digits) is the code for, at `now` (seconds
/// since 1970): the current step or one either side, for clocks a little off.
pub fn matched_step(secret: &[u8], typed: &str, now: i64) -> Option<i64> {
    matched_step_after(secret, typed, now, i64::MIN)
}

/// Like [`matched_step`], but only steps after `last_used_step` count, so a
/// code can't be used twice.
pub fn matched_step_after(
    secret: &[u8],
    typed: &str,
    now: i64,
    last_used_step: i64,
) -> Option<i64> {
    if secret.len() < MIN_SECRET_LEN {
        return None;
    }
    if typed.len() != 6 || !typed.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let current = now.div_euclid(STEP);
    let mut matched = None;
    // Every candidate is checked, without stopping early, so the time taken
    // doesn't hint at which step was close.
    for step in [current - 1, current, current + 1] {
        let Some(code) = code_at(secret, step) else {
            continue;
        };
        let expected = format!("{code:06}");
        // Constant time, as Bottleship's own check was (`subtle`); the
        // lengths are both six, checked above.
        let same: bool =
            subtle::ConstantTimeEq::ct_eq(expected.as_bytes(), typed.as_bytes()).into();
        if same && step > last_used_step && matched.is_none() {
            matched = Some(step);
        }
    }
    matched
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    const RFC_SECRET: &[u8] = b"12345678901234567890";

    /// RFC 6238, appendix B (SHA-1): the 8-digit codes end in our 6.
    #[test]
    fn matches_the_rfc_6238_test_vectors() {
        for (time, eight_digits) in [
            (59, 94_287_082u32),
            (1_111_111_109, 7_081_804),
            (1_111_111_111, 14_050_471),
            (1_234_567_890, 89_005_924),
            (2_000_000_000, 69_279_037),
            (20_000_000_000, 65_353_130),
        ] {
            assert_eq!(
                code_at(RFC_SECRET, time / STEP).unwrap(),
                eight_digits % 1_000_000,
                "{time}"
            );
        }
        assert_eq!(code_at(RFC_SECRET, -1), None);
    }

    #[test]
    fn base32_matches_rfc_4648_and_what_both_programs_wrote() {
        assert_eq!(base32_encode(b""), "");
        assert_eq!(base32_encode(b"f"), "MY");
        assert_eq!(base32_encode(b"fo"), "MZXQ");
        assert_eq!(base32_encode(b"foobar"), "MZXW6YTBOI");
        // The same text both programs showed before, for a fixed secret.
        assert_eq!(
            base32_encode(RFC_SECRET),
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
        );
        assert_eq!(
            base32_encode(&[7u8; 20]),
            "A4DQOBYHA4DQOBYHA4DQOBYHA4DQOBYH"
        );
    }

    #[test]
    fn base32_decode_is_lenient_in_the_old_ways() {
        let text = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        assert_eq!(base32_decode(text).unwrap(), RFC_SECRET);
        assert_eq!(base32_decode(&text.to_lowercase()).unwrap(), RFC_SECRET);
        assert_eq!(base32_decode("MZXW6YTBOI======").unwrap(), b"foobar");
        assert_eq!(base32_decode("MZXW6===YTBOI").unwrap(), b"foobar");
        assert_eq!(base32_decode("MY").unwrap(), b"f");
        // Leftover bits in the last letter are ignored.
        assert_eq!(base32_decode("MZ").unwrap(), b"f");
        assert_eq!(base32_decode("").unwrap(), b"");
        assert_eq!(base32_decode("M").unwrap(), b"");
        // A dangling final letter (3 or 6 extra letters) is ignored too.
        assert_eq!(base32_decode("MZX").unwrap(), b"f");
        assert_eq!(base32_decode("MZXW6Y").unwrap(), b"foo");
        // Spaces and letters outside the alphabet are refused.
        assert_eq!(base32_decode("MZXW 6YTB"), None);
        assert_eq!(base32_decode("MZXW1YTB"), None);
        assert_eq!(base32_decode("MZXW6YT!"), None);
    }

    #[test]
    fn a_step_is_found_one_either_side_only() {
        let now = 1_111_111_111;
        let step = now / STEP;
        let code = |at: i64| format!("{:06}", code_at(RFC_SECRET, at).unwrap());
        assert_eq!(matched_step(RFC_SECRET, &code(step), now), Some(step));
        assert_eq!(
            matched_step(RFC_SECRET, &code(step - 1), now),
            Some(step - 1)
        );
        assert_eq!(
            matched_step(RFC_SECRET, &code(step + 1), now),
            Some(step + 1)
        );
        assert_eq!(matched_step(RFC_SECRET, &code(step - 2), now), None);
        assert_eq!(matched_step(RFC_SECRET, &code(step + 2), now), None);
        // Only steps after the last used one count.
        assert_eq!(matched_step_after(RFC_SECRET, &code(step), now, step), None);
        assert_eq!(
            matched_step_after(RFC_SECRET, &code(step + 1), now, step),
            Some(step + 1)
        );
    }

    #[test]
    fn only_six_digits_and_long_enough_secrets_count() {
        for typed in ["", "12345", "1234567", "12345a", " 50471", "+50471"] {
            assert_eq!(matched_step(RFC_SECRET, typed, 59), None, "{typed:?}");
        }
        assert_eq!(matched_step(RFC_SECRET, "287082", 59), Some(1));
        // 15 bytes is under 128 bits.
        assert_eq!(matched_step(&RFC_SECRET[..15], "287082", 59), None);
    }
}
