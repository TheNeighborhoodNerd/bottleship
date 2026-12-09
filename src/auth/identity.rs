//! The signed identity header (step 28, `f104`).
//!
//! Next to `X-Bottleship-User`, the gate's "let them in" answer carries
//! `X-Bottleship-User-Signature`: proof that Bottleship itself named this
//! person, for this app, just now. An app reached around Caddy (its own port
//! open on the home network) can be sent any `X-Bottleship-User` by anyone;
//! with the signature, whatever checks it can tell a forged name apart.
//!
//! Ed25519, through `ring` (already used for TLS): Bottleship keeps the
//! private half, worked out from its key file, and serves the public half at
//! [`PUBLIC_KEY_PATH`], so apps, plugins and the API can check a signature
//! without holding any secret.
//!
//! The header: `v1 t=<unix seconds> h=<app address> s=<signature>`, the
//! signature in URL-safe base64 without padding, over the lines
//! `bottleship-user v1`, the time, the address (lower case) and the
//! `X-Bottleship-User` value exactly as sent, joined with `\n`.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};

use super::secrets::SecretKey;

/// The header Caddy copies to the app with `X-Bottleship-User`.
pub const SIGNATURE_HEADER: &str = "x-bottleship-user-signature";
/// Where Bottleship's public key is served, for anything that checks.
pub const PUBLIC_KEY_PATH: &str = "/.well-known/bottleship-user-key";
/// How long a signature is good for, in seconds (either way, for clocks a
/// little apart).
pub const GOOD_FOR: i64 = 60;

const PURPOSE: &[u8] = b"bottleship identity signing v1";

/// Signs who the gate let in.
pub struct IdentitySigner {
    pair: Ed25519KeyPair,
}

impl IdentitySigner {
    pub(crate) fn new(key: &SecretKey) -> Option<Self> {
        let seed = key.derived(PURPOSE)?;
        let pair = Ed25519KeyPair::from_seed_unchecked(&seed).ok()?;
        Some(Self { pair })
    }

    /// The public half, in URL-safe base64.
    pub fn public_key(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.pair.public_key().as_ref())
    }

    /// The header value for `user` (as `X-Bottleship-User` carries it) at
    /// app address `host`.
    pub fn sign(&self, user: &str, host: &str, now: i64) -> String {
        let host = host.trim().to_ascii_lowercase();
        let signature = self.pair.sign(message(user, &host, now).as_bytes());
        format!(
            "v1 t={now} h={host} s={}",
            URL_SAFE_NO_PAD.encode(signature.as_ref())
        )
    }
}

fn message(user: &str, host: &str, at: i64) -> String {
    format!("bottleship-user v1\n{at}\n{host}\n{user}")
}

/// Why a signature was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadSignature {
    /// Not in the `v1 t=… h=… s=…` form.
    Unreadable,
    /// Older (or newer) than [`GOOD_FOR`] seconds.
    OutOfTime,
    /// Made for another app's address.
    OtherApp,
    /// Doesn't match the name, time and address with this public key.
    Forged,
}

/// Checks a signature header against the `X-Bottleship-User` value, the app
/// address the visit was for, and Bottleship's public key (URL-safe base64).
/// What an app or plugin does, written here once so it is tested.
pub fn verify(
    public_key: &str,
    user: &str,
    host: &str,
    header: &str,
    now: i64,
) -> Result<(), BadSignature> {
    let mut at = None;
    let mut signed_host = None;
    let mut signature = None;
    let mut parts = header.split(' ');
    if parts.next() != Some("v1") {
        return Err(BadSignature::Unreadable);
    }
    for part in parts {
        match part.split_once('=') {
            // Digits only: one way to write each time.
            Some(("t", value))
                if at.is_none()
                    && !value.is_empty()
                    && value.bytes().all(|b| b.is_ascii_digit()) =>
            {
                at = value.parse::<i64>().ok();
            }
            Some(("h", value)) if signed_host.is_none() => signed_host = Some(value),
            Some(("s", value)) if signature.is_none() => signature = Some(value),
            _ => return Err(BadSignature::Unreadable),
        }
    }
    let (Some(at), Some(signed_host), Some(signature)) = (at, signed_host, signature) else {
        return Err(BadSignature::Unreadable);
    };
    if now.abs_diff(at) > GOOD_FOR.unsigned_abs() {
        return Err(BadSignature::OutOfTime);
    }
    let host = host.trim().to_ascii_lowercase();
    if signed_host != host {
        return Err(BadSignature::OtherApp);
    }
    let key = URL_SAFE_NO_PAD
        .decode(public_key)
        .map_err(|_| BadSignature::Unreadable)?;
    let signature = URL_SAFE_NO_PAD
        .decode(signature)
        .map_err(|_| BadSignature::Unreadable)?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(message(user, &host, at).as_bytes(), &signature)
        .map_err(|_| BadSignature::Forged)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn signer() -> IdentitySigner {
        IdentitySigner::new(&SecretKey::random().unwrap()).unwrap()
    }

    #[test]
    fn a_signature_checks_out_for_its_name_app_and_time() {
        let signer = signer();
        let key = signer.public_key();
        let header = signer.sign("S%C3%B6ren", "Sonarr.Example.com", 1000);
        assert_eq!(
            verify(&key, "S%C3%B6ren", "sonarr.example.com", &header, 1030),
            Ok(())
        );
    }

    #[test]
    fn anything_changed_is_refused() {
        let signer = signer();
        let key = signer.public_key();
        let header = signer.sign("robin", "sonarr.example.com", 1000);
        let check =
            |user: &str, host: &str, header: &str, now: i64| verify(&key, user, host, header, now);
        assert_eq!(
            check("sam", "sonarr.example.com", &header, 1000),
            Err(BadSignature::Forged)
        );
        assert_eq!(
            check("robin", "radarr.example.com", &header, 1000),
            Err(BadSignature::OtherApp)
        );
        assert_eq!(
            check("robin", "sonarr.example.com", &header, 1061),
            Err(BadSignature::OutOfTime)
        );
        let moved = header.replace("t=1000", "t=1010");
        assert_eq!(
            check("robin", "sonarr.example.com", &moved, 1010),
            Err(BadSignature::Forged)
        );
        for broken in [
            "",
            "v2 t=1 h=a s=b",
            "v1 t=1000 h=sonarr.example.com",
            "v1 t=x h=a s=b",
            &format!("{header} s=again"),
        ] {
            assert_eq!(
                check("robin", "sonarr.example.com", broken, 1000),
                Err(BadSignature::Unreadable),
                "{broken}"
            );
        }
        // Another Bottleship's key doesn't check out.
        let other = super::tests::signer().public_key();
        assert_eq!(
            verify(&other, "robin", "sonarr.example.com", &header, 1000),
            Err(BadSignature::Forged)
        );
    }

    #[test]
    fn the_same_key_file_gives_the_same_key() {
        let key = SecretKey::random().unwrap();
        assert_eq!(
            IdentitySigner::new(&key).unwrap().public_key(),
            IdentitySigner::new(&key).unwrap().public_key()
        );
    }
}
