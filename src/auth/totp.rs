//! Two-factor codes from an authenticator app (f44), and recovery codes.
//!
//! The six-digit codes follow the usual standard (RFC 6238: SHA-1, 30-second
//! steps), which is what every authenticator app expects.

use ghostship_proto::totp as core;

use super::secrets::{RandomUnavailable, random_bytes};

const SECRET_LEN: usize = 20;
/// How many recovery codes an account gets at set-up.
pub const RECOVERY_CODE_COUNT: usize = 10;

/// Recovery codes use an alphabet with no look-alike letters (Crockford's
/// base32: no I, L, O or U). A typed O, I or L is read as the digit it
/// resembles.
const RECOVERY_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The shared secret behind an account's codes.
#[derive(Clone, PartialEq, Eq)]
pub struct TotpSecret {
    bytes: [u8; SECRET_LEN],
}

// Wiped from memory when dropped (#142).
impl Drop for TotpSecret {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.bytes);
    }
}

impl std::fmt::Debug for TotpSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TotpSecret(hidden)")
    }
}

impl TotpSecret {
    pub fn generate() -> Result<Self, RandomUnavailable> {
        Ok(Self {
            bytes: random_bytes()?,
        })
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Some(Self {
            bytes: bytes.try_into().ok()?,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The secret as text, for typing into an app by hand.
    pub fn as_text(&self) -> String {
        core::base32_encode(&self.bytes)
    }

    /// The address an authenticator app reads from a QR code.
    pub fn app_address(&self, site_name: &str, username: &str) -> String {
        format!(
            "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits=6&period=30",
            percent_encode(site_name),
            percent_encode(username),
            self.as_text(),
            percent_encode(site_name),
        )
    }

    /// The code an app would show at `now` (seconds since 1970).
    pub fn code_at(&self, now: i64) -> Option<String> {
        core::code_at(&self.bytes, now.div_euclid(core::STEP)).map(|code| format!("{code:06}"))
    }

    /// Checks a typed code. Accepts the current 30-second step and one either
    /// side (for clocks that are slightly off), and never a step at or before
    /// `last_used_step`, so a code can't be used twice.
    ///
    /// Returns the step that matched; the caller must store it as the new
    /// `last_used_step`.
    pub fn check(&self, typed: &str, now: i64, last_used_step: i64) -> Option<i64> {
        let typed = typed.trim();
        if typed.len() != 6 || !typed.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        core::matched_step_after(&self.bytes, typed, now, last_used_step)
    }
}

/// True if the text looks like a six-digit app code (as opposed to a
/// recovery code).
pub fn looks_like_app_code(typed: &str) -> bool {
    let typed = typed.trim();
    typed.len() == 6 && typed.bytes().all(|byte| byte.is_ascii_digit())
}

/// Makes a fresh set of recovery codes, shown to the person once.
pub fn new_recovery_codes() -> Result<Vec<String>, RandomUnavailable> {
    let mut codes = Vec::with_capacity(RECOVERY_CODE_COUNT);
    for _ in 0..RECOVERY_CODE_COUNT {
        // 16 characters of 5 random bits each: far too many to guess, even
        // for someone holding a stolen copy of the database.
        let random = random_bytes::<16>()?;
        let mut code = String::with_capacity(19);
        for (position, byte) in random.iter().enumerate() {
            if position > 0 && position % 4 == 0 {
                code.push('-');
            }
            code.push(char::from(RECOVERY_ALPHABET[usize::from(byte & 0x1f)]));
        }
        codes.push(code);
    }
    Ok(codes)
}

/// Tidies a typed recovery code so `abcde fghjk` and `ABCDE-FGHJK` match.
pub fn normalise_recovery_code(typed: &str) -> String {
    typed
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .map(|character| match character.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect()
}

fn percent_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// The secret used by the standard's own test values (RFC 6238, appendix B).
    fn standard_secret() -> TotpSecret {
        TotpSecret::from_bytes(b"12345678901234567890").unwrap()
    }

    #[test]
    fn codes_match_the_standards_published_examples() {
        let secret = standard_secret();
        // The standard lists 8-digit codes; Bottleship's 6 digits are their endings.
        for (now, expected) in [
            (59, "287082"),
            (1_111_111_109, "081804"),
            (1_111_111_111, "050471"),
            (1_234_567_890, "005924"),
            (2_000_000_000, "279037"),
            (20_000_000_000, "353130"),
        ] {
            assert_eq!(secret.code_at(now).unwrap(), expected, "at {now}");
        }
    }

    #[test]
    fn the_secret_is_shown_in_the_form_apps_expect() {
        let secret = standard_secret();
        assert_eq!(secret.as_text(), "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert_eq!(
            secret.app_address("My Bottleship", "sam@home"),
            "otpauth://totp/My%20Bottleship:sam%40home?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=My%20Bottleship&algorithm=SHA1&digits=6&period=30"
        );
    }

    #[test]
    fn a_code_is_accepted_now_and_one_step_either_side_only() {
        let secret = standard_secret();
        let now = 1_111_111_111;
        let step = now / 30;

        assert_eq!(
            secret.check(&secret.code_at(now).unwrap(), now, 0),
            Some(step)
        );
        assert_eq!(
            secret.check(&secret.code_at(now - 30).unwrap(), now, 0),
            Some(step - 1)
        );
        assert_eq!(
            secret.check(&secret.code_at(now + 30).unwrap(), now, 0),
            Some(step + 1)
        );
        assert_eq!(
            secret.check(&secret.code_at(now - 60).unwrap(), now, 0),
            None
        );
        assert_eq!(
            secret.check(&secret.code_at(now + 60).unwrap(), now, 0),
            None
        );
    }

    #[test]
    fn a_code_cannot_be_used_twice() {
        let secret = standard_secret();
        let now = 1_111_111_111;
        let code = secret.code_at(now).unwrap();

        let used = secret.check(&code, now, 0).unwrap();
        assert_eq!(secret.check(&code, now, used), None);
        // Nor can the code from the step before it.
        assert_eq!(
            secret.check(&secret.code_at(now - 30).unwrap(), now, used),
            None
        );
        // The next step's code still works.
        assert!(
            secret
                .check(&secret.code_at(now + 30).unwrap(), now + 30, used)
                .is_some()
        );
    }

    #[test]
    fn anything_that_is_not_six_digits_is_refused() {
        let secret = standard_secret();
        for typed in ["", "12345", "1234567", "12345a", "+50471", "05 471"] {
            assert_eq!(secret.check(typed, 1_111_111_111, 0), None, "{typed:?}");
        }
        // Spaces around a pasted code are forgiven.
        assert!(secret.check(" 050471 ", 1_111_111_111, 0).is_some());
    }

    #[test]
    fn recovery_codes_are_distinct_readable_and_forgiving_to_type() {
        let codes = new_recovery_codes().unwrap();
        assert_eq!(codes.len(), RECOVERY_CODE_COUNT);
        for code in &codes {
            assert_eq!(code.len(), 19);
            assert_eq!(code.split('-').count(), 4);
            assert!(!code.contains(['O', 'I', 'L', 'U']));
            assert!(!looks_like_app_code(code));
        }
        let mut unique = codes.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), codes.len());

        assert_eq!(normalise_recovery_code(" abcde fghjk "), "ABCDEFGHJK");
        assert_eq!(normalise_recovery_code("ABCDE-FGHJK"), "ABCDEFGHJK");
        // Look-alikes typed by mistake are read as the digits they resemble.
        assert_eq!(normalise_recovery_code("OIL2-3456"), "01123456");
    }

    #[test]
    fn two_secrets_are_never_the_same() {
        assert_ne!(
            TotpSecret::generate().unwrap(),
            TotpSecret::generate().unwrap()
        );
    }
}
