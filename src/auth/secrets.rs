//! Random tokens, one-way fingerprints, and the key that seals stored secrets.

use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use sha2::{Digest, Sha256};

/// Name of the key file, kept beside the database in the data folder.
pub const KEY_FILE: &str = "bottleship.key";

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;

/// The operating system's random source failed. Nothing sensible can be done
/// except refuse the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RandomUnavailable;

pub fn random_bytes<const N: usize>() -> Result<[u8; N], RandomUnavailable> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|_| RandomUnavailable)?;
    Ok(bytes)
}

pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

/// Letters and digits for passwords Bottleship makes, without the ones that look
/// alike when read off a screen (0 and O, 1, l and I).
const PASSWORD_LETTERS: &[u8] = b"abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Length of a password Bottleship makes (about 116 bits).
pub const TEMPORARY_PASSWORD_CHARS: usize = 20;

/// A password Bottleship makes for someone, shown once and changed at their next
/// sign-in. An admin never has to type one.
pub fn temporary_password() -> Result<String, RandomUnavailable> {
    random_password(TEMPORARY_PASSWORD_CHARS)
}

/// `chars` random letters and digits from the same alphabet (an app
/// template's empty password field, for example).
pub fn random_password(chars: usize) -> Result<String, RandomUnavailable> {
    // Bytes at or above the largest multiple of the alphabet's size are
    // skipped, so every letter is equally likely.
    let usable = 256 - 256 % PASSWORD_LETTERS.len();
    let mut password = String::with_capacity(chars);
    while password.len() < chars {
        for byte in random_bytes::<32>()? {
            if usize::from(byte) < usable && password.len() < chars {
                password.push(char::from(
                    PASSWORD_LETTERS[usize::from(byte) % PASSWORD_LETTERS.len()],
                ));
            }
        }
    }
    Ok(password)
}

/// A long random token handed to a browser (a session, or a login waiting for
/// its second step). Bottleship stores only its fingerprint, so a stolen copy of
/// the database can't be used to log in.
pub fn new_token() -> Result<String, RandomUnavailable> {
    Ok(hex(&random_bytes::<32>()?))
}

/// Crockford's base32: digits and capitals without I, L, O and U, so a code
/// read aloud or off a screen is hard to get wrong.
const CODE_LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Characters in an invite code (80 bits).
pub const INVITE_CODE_CHARS: usize = 16;

/// A short invite code a person can type: 10 random bytes written as 16
/// Crockford base32 characters, without dashes. Shown with
/// [`invite_code_shown`].
pub fn invite_code() -> Result<String, RandomUnavailable> {
    let bytes = random_bytes::<10>()?;
    let mut code = String::with_capacity(INVITE_CODE_CHARS);
    let mut bits: u32 = 0;
    let mut held = 0;
    for byte in bytes {
        bits = (bits << 8) | u32::from(byte);
        held += 8;
        while held >= 5 {
            held -= 5;
            let index = usize::try_from((bits >> held) & 0x1f).unwrap_or(0);
            code.push(char::from(CODE_LETTERS[index]));
        }
        bits &= (1 << held) - 1;
    }
    Ok(code)
}

/// An invite code in groups of four, for the screen and for typing. An own
/// code (shorter or longer than a made one) is shown as it is.
pub fn invite_code_shown(code: &str) -> String {
    if code.chars().count() != INVITE_CODE_CHARS {
        return code.to_string();
    }
    let mut shown = String::with_capacity(code.len() + code.len() / 4);
    for (index, letter) in code.chars().enumerate() {
        if index > 0 && index % 4 == 0 {
            shown.push('-');
        }
        shown.push(letter);
    }
    shown
}

/// Reads a typed invite code the forgiving way: case doesn't matter, spaces
/// and dashes are ignored, O reads as 0 and I and L as 1. `None` unless the
/// result is a whole code.
pub fn read_invite_code(typed: &str) -> Option<String> {
    let mut code = String::with_capacity(INVITE_CODE_CHARS);
    for letter in typed.chars() {
        let letter = match letter.to_ascii_uppercase() {
            ' ' | '-' => continue,
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        };
        if !letter.is_ascii() || !CODE_LETTERS.contains(&(letter as u8)) {
            return None;
        }
        code.push(letter);
    }
    (code.len() == INVITE_CODE_CHARS).then_some(code)
}

/// The fingerprint Bottleship stores in place of a token or recovery code. One-way:
/// the token can't be worked out from it. Tokens are long and random, so a
/// fast fingerprint is safe here (unlike for passwords).
pub fn fingerprint(secret: &str) -> Vec<u8> {
    Sha256::digest(secret.as_bytes()).to_vec()
}

#[derive(Debug)]
pub enum KeyError {
    Unreadable { path: PathBuf, reason: String },
    WrongSize { path: PathBuf },
    Random,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, reason } => write!(
                f,
                "can't use the key file {}: {reason}. Check the data folder's owner and permissions.",
                path.display()
            ),
            Self::WrongSize { path } => write!(
                f,
                "the key file {} is damaged (wrong size). Restore it from a backup; without it, two-factor set-ups can't be read and must be reset.",
                path.display()
            ),
            Self::Random => write!(f, "the system's random number source is not working"),
        }
    }
}

impl std::error::Error for KeyError {}

/// The key that seals two-factor secrets before they go into the database.
///
/// It lives in its own file beside the database, so a leaked database file
/// alone doesn't give away anyone's two-factor secret. A backup needs both
/// files.
#[derive(Clone)]
pub struct SecretKey {
    bytes: [u8; KEY_LEN],
}

// The key is wiped from memory when the last copy goes (#142).
impl Drop for SecretKey {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.bytes);
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey(hidden)")
    }
}

/// Sealed data that could not be opened: wrong key, or it was changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CannotOpen;

impl SecretKey {
    /// Reads the key file from the data folder, creating it on first start.
    pub fn load_or_create(data_dir: &Path) -> Result<Self, KeyError> {
        let path = data_dir.join(KEY_FILE);
        let unreadable = |error: std::io::Error| KeyError::Unreadable {
            path: path.clone(),
            reason: error.to_string(),
        };

        if path.exists() {
            let bytes = fs::read(&path).map_err(unreadable)?;
            let bytes: [u8; KEY_LEN] = bytes
                .try_into()
                .map_err(|_| KeyError::WrongSize { path: path.clone() })?;
            return Ok(Self { bytes });
        }

        let bytes = random_bytes::<KEY_LEN>().map_err(|_| KeyError::Random)?;
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        {
            // Only Bottleship's own user may read the key.
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(unreadable)?;
        file.write_all(&bytes).map_err(unreadable)?;
        file.sync_all().map_err(unreadable)?;
        Ok(Self { bytes })
    }

    /// A key for one purpose, worked out from this one (HMAC-SHA256 of the
    /// purpose's name), so a new kind of key needs no new file and comes
    /// back with a backup's key file.
    pub(crate) fn derived(&self, purpose: &[u8]) -> Option<[u8; 32]> {
        use hmac::{Hmac, KeyInit, Mac};
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(&self.bytes).ok()?;
        mac.update(purpose);
        Some(mac.finalize().into_bytes().into())
    }

    /// A throwaway key for tests.
    pub fn random() -> Result<Self, RandomUnavailable> {
        Ok(Self {
            bytes: random_bytes()?,
        })
    }

    /// Seals `secret`. `bound_to` ties the result to one owner (an account
    /// number), so a sealed value copied onto another row won't open.
    pub fn seal(&self, secret: &[u8], bound_to: &[u8]) -> Result<Vec<u8>, RandomUnavailable> {
        let nonce = random_bytes::<NONCE_LEN>()?;
        let cipher = ChaCha20Poly1305::new(&Key::from(self.bytes));
        let sealed = cipher
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: secret,
                    aad: bound_to,
                },
            )
            .map_err(|_| RandomUnavailable)?;
        let mut out = Vec::with_capacity(NONCE_LEN + sealed.len());
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    pub fn open(&self, sealed: &[u8], bound_to: &[u8]) -> Result<Vec<u8>, CannotOpen> {
        if sealed.len() < NONCE_LEN {
            return Err(CannotOpen);
        }
        let (nonce, body) = sealed.split_at(NONCE_LEN);
        let nonce = Nonce::try_from(nonce).map_err(|_| CannotOpen)?;
        let cipher = ChaCha20Poly1305::new(&Key::from(self.bytes));
        cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: body,
                    aad: bound_to,
                },
            )
            .map_err(|_| CannotOpen)
    }
}

/// Seals and opens app widgets' keys (an API key, or Pi-hole's password),
/// with Bottleship's key file, like two-factor secrets (app widgets, step 13).
///
/// Each sealed key is tied to its tile (`widget-tile:<id>`), so a sealed
/// key copied onto another tile won't open, and nothing sealed for a
/// two-factor secret (`second-step:<account>`) opens here. It hands out
/// nothing else of the key file.
#[derive(Clone)]
pub struct WidgetSealer {
    key: Arc<SecretKey>,
}

impl fmt::Debug for WidgetSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WidgetSealer(hidden)")
    }
}

impl WidgetSealer {
    /// A sealer with a new random key, for tests.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        #[allow(clippy::unwrap_used)]
        Self::new(Arc::new(SecretKey::random().unwrap()))
    }

    pub(super) fn new(key: Arc<SecretKey>) -> Self {
        Self { key }
    }

    fn connection_owner(connection: i64) -> Vec<u8> {
        format!("app-connection:{connection}").into_bytes()
    }

    /// Seals an app connection's key (step 29), tied to that connection, so
    /// it won't open for a tile or another connection.
    pub fn seal_connection(
        &self,
        connection: i64,
        secret: &str,
    ) -> Result<Vec<u8>, RandomUnavailable> {
        self.key
            .seal(secret.as_bytes(), &Self::connection_owner(connection))
    }

    pub fn open_connection(&self, connection: i64, sealed: &[u8]) -> Option<String> {
        self.key
            .open(sealed, &Self::connection_owner(connection))
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    }

    fn owner(tile: i64) -> Vec<u8> {
        format!("widget-tile:{tile}").into_bytes()
    }

    pub fn seal(&self, tile: i64, secret: &str) -> Result<Vec<u8>, RandomUnavailable> {
        self.key.seal(secret.as_bytes(), &Self::owner(tile))
    }

    /// `None` if it doesn't open (another tile's, changed, or another key
    /// file): the widget then says its key needs entering again.
    pub fn open(&self, tile: i64, sealed: &[u8]) -> Option<String> {
        let opened = self.key.open(sealed, &Self::owner(tile)).ok()?;
        String::from_utf8(opened).ok()
    }
}

/// Seals and opens the stretched backup passphrase with Bottleship's key file, so
/// scheduled backups can be locked with no admin there (step 14). Tied to
/// `backup-key`, so nothing sealed for anything else opens here.
#[derive(Clone)]
pub struct BackupSealer {
    key: Arc<SecretKey>,
}

impl fmt::Debug for BackupSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BackupSealer(hidden)")
    }
}

impl BackupSealer {
    pub(super) fn new(key: Arc<SecretKey>) -> Self {
        Self { key }
    }

    pub fn seal(&self, secret: &[u8]) -> Result<Vec<u8>, RandomUnavailable> {
        self.key.seal(secret, b"backup-key")
    }

    pub fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        self.key.open(sealed, b"backup-key").ok()
    }
}

/// Seals and opens the mail service's password with Bottleship's key file, so
/// Bottleship can send mail with no admin there (step 16). Tied to
/// `mail-password`, so nothing sealed for anything else opens here.
#[derive(Clone)]
pub struct MailSealer {
    key: Arc<SecretKey>,
}

impl fmt::Debug for MailSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MailSealer(hidden)")
    }
}

impl MailSealer {
    const OWNER: &'static [u8] = b"mail-password";

    pub(super) fn new(key: Arc<SecretKey>) -> Self {
        Self { key }
    }

    pub fn seal(&self, secret: &[u8]) -> Result<Vec<u8>, RandomUnavailable> {
        self.key.seal(secret, Self::OWNER)
    }

    pub fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        self.key.open(sealed, Self::OWNER).ok()
    }
}

/// Seals and opens the name and password of Traefik's dashboard (0.0.6).
/// Tied to `traefik-login`.
#[derive(Clone)]
pub struct TraefikSealer {
    key: Arc<SecretKey>,
}

impl fmt::Debug for TraefikSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TraefikSealer(hidden)")
    }
}

impl TraefikSealer {
    const OWNER: &'static [u8] = b"traefik-login";

    pub(super) fn new(key: Arc<SecretKey>) -> Self {
        Self { key }
    }

    pub fn seal(&self, secret: &[u8]) -> Result<Vec<u8>, RandomUnavailable> {
        self.key.seal(secret, Self::OWNER)
    }

    pub fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        self.key.open(sealed, Self::OWNER).ok()
    }
}

/// Seals and opens Pi-hole's app password (step 28: "send home devices
/// straight to Caddy"). Tied to `pihole-password`.
#[derive(Clone)]
pub struct PiholeSealer {
    key: Arc<SecretKey>,
}

impl fmt::Debug for PiholeSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PiholeSealer(hidden)")
    }
}

impl PiholeSealer {
    const OWNER: &'static [u8] = b"pihole-password";

    pub(super) fn new(key: Arc<SecretKey>) -> Self {
        Self { key }
    }

    pub fn seal(&self, secret: &[u8]) -> Result<Vec<u8>, RandomUnavailable> {
        self.key.seal(secret, Self::OWNER)
    }

    pub fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        self.key.open(sealed, Self::OWNER).ok()
    }
}

/// Seals and opens the secret of a link to the network map (0.0.6), for the
/// admin's Copy button. Each is tied to its own fingerprint.
#[derive(Clone)]
pub struct MapShareSealer {
    key: Arc<SecretKey>,
}

impl fmt::Debug for MapShareSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MapShareSealer(hidden)")
    }
}

impl MapShareSealer {
    pub(super) fn new(key: Arc<SecretKey>) -> Self {
        Self { key }
    }

    fn owner(fingerprint: &[u8]) -> Vec<u8> {
        [b"map-share-", fingerprint].concat()
    }

    pub fn seal(&self, fingerprint: &[u8], code: &str) -> Result<Vec<u8>, RandomUnavailable> {
        self.key.seal(code.as_bytes(), &Self::owner(fingerprint))
    }

    pub fn open(&self, fingerprint: &[u8], sealed: &[u8]) -> Option<String> {
        self.key
            .open(sealed, &Self::owner(fingerprint))
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    }

    /// A sealer with a new random key, for tests.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        #[allow(clippy::unwrap_used)]
        Self::new(Arc::new(SecretKey::random().unwrap()))
    }
}

/// Seals and opens the Cloudflare API token and the tunnel's token (step
/// 43), each tied to its purpose.
#[derive(Clone)]
pub struct CloudflareSealer {
    key: Arc<SecretKey>,
}

impl fmt::Debug for CloudflareSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CloudflareSealer(hidden)")
    }
}

impl CloudflareSealer {
    pub(super) fn new(key: Arc<SecretKey>) -> Self {
        Self { key }
    }

    fn owner(purpose: &str) -> Vec<u8> {
        ["cloudflare-", purpose].concat().into_bytes()
    }

    pub fn seal(&self, purpose: &str, secret: &str) -> Result<Vec<u8>, RandomUnavailable> {
        self.key.seal(secret.as_bytes(), &Self::owner(purpose))
    }

    pub fn open(&self, purpose: &str, sealed: &[u8]) -> Option<String> {
        self.key
            .open(sealed, &Self::owner(purpose))
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    }

    /// A sealer with a new random key, for tests.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        #[allow(clippy::unwrap_used)]
        Self::new(Arc::new(SecretKey::random().unwrap()))
    }
}

/// Seals and opens a Git source's webhook secret and read token (step 34),
/// each tied to its site and purpose, so neither opens for another site or
/// as the other.
#[derive(Clone)]
pub struct GitSealer {
    key: Arc<SecretKey>,
}

impl fmt::Debug for GitSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GitSealer(hidden)")
    }
}

impl GitSealer {
    pub(super) fn new(key: Arc<SecretKey>) -> Self {
        Self { key }
    }

    /// A sealer with a new random key, for tests elsewhere.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        #[allow(clippy::unwrap_used)]
        Self::new(Arc::new(SecretKey::random().unwrap()))
    }

    fn owner(site: i64, purpose: &str) -> Vec<u8> {
        format!("git-{purpose}:{site}").into_bytes()
    }

    pub fn seal(
        &self,
        site: i64,
        purpose: &str,
        secret: &str,
    ) -> Result<Vec<u8>, RandomUnavailable> {
        self.key
            .seal(secret.as_bytes(), &Self::owner(site, purpose))
    }

    pub fn open(&self, site: i64, purpose: &str, sealed: &[u8]) -> Option<String> {
        self.key
            .open(sealed, &Self::owner(site, purpose))
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    }
}

/// Seals and opens Jellyfin's API key (for importing its users) with Bottleship's
/// key file (step 17). Tied to `jellyfin-api-key`.
#[derive(Clone)]
pub struct JellyfinSealer {
    key: Arc<SecretKey>,
}

impl fmt::Debug for JellyfinSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JellyfinSealer(hidden)")
    }
}

impl JellyfinSealer {
    const OWNER: &'static [u8] = b"jellyfin-api-key";

    pub(super) fn new(key: Arc<SecretKey>) -> Self {
        Self { key }
    }

    pub fn seal(&self, secret: &[u8]) -> Result<Vec<u8>, RandomUnavailable> {
        self.key.seal(secret, Self::OWNER)
    }

    pub fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        self.key.open(sealed, Self::OWNER).ok()
    }
}

/// Seals and opens the Plex owner's token (for listing who a server is shared with) with Bottleship's
/// key file (step 18). Tied to `plex-owner-token`.
#[derive(Clone)]
pub struct PlexSealer {
    key: Arc<SecretKey>,
}

impl fmt::Debug for PlexSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PlexSealer(hidden)")
    }
}

impl PlexSealer {
    const OWNER: &'static [u8] = b"plex-owner-token";

    pub(super) fn new(key: Arc<SecretKey>) -> Self {
        Self { key }
    }

    pub fn seal(&self, secret: &[u8]) -> Result<Vec<u8>, RandomUnavailable> {
        self.key.seal(secret, Self::OWNER)
    }

    pub fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        self.key.open(sealed, Self::OWNER).ok()
    }
}

/// Seals and opens the password of a database check (0.0.5) with Bottleship's
/// key file. Each is tied to the check's address, so a sealed password
/// copied onto another check won't open, and nothing sealed for anything else
/// opens here. Nothing else of the key file is handed out.
#[derive(Clone)]
pub struct CheckSealer {
    key: Arc<SecretKey>,
}

impl fmt::Debug for CheckSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CheckSealer(hidden)")
    }
}

impl CheckSealer {
    pub(super) fn new(key: Arc<SecretKey>) -> Self {
        Self { key }
    }

    fn owner(address: &str) -> Vec<u8> {
        ["status-check:", address].concat().into_bytes()
    }

    pub fn seal(&self, address: &str, secret: &str) -> Result<Vec<u8>, RandomUnavailable> {
        self.key.seal(secret.as_bytes(), &Self::owner(address))
    }

    pub fn open(&self, address: &str, sealed: &[u8]) -> Option<String> {
        self.key
            .open(sealed, &Self::owner(address))
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    }

    /// A sealer with a new random key, for tests.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        #[allow(clippy::unwrap_used)]
        Self::new(Arc::new(SecretKey::random().unwrap()))
    }
}

/// Seals and opens the client secrets of sign-in services (step 19) with
/// Bottleship's key file. Tied to `login-provider-secret`.
#[derive(Clone)]
pub struct ProviderSealer {
    key: Arc<SecretKey>,
}

impl fmt::Debug for ProviderSealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProviderSealer(hidden)")
    }
}

impl ProviderSealer {
    const OWNER: &'static [u8] = b"login-provider-secret";

    pub(super) fn new(key: Arc<SecretKey>) -> Self {
        Self { key }
    }

    /// Tied to the service's issuer too (#142), so one service's sealed
    /// secret can't be moved onto another's row and opened there.
    fn owner(issuer: &str) -> Vec<u8> {
        [Self::OWNER, b"\n", issuer.as_bytes()].concat()
    }

    pub fn seal(&self, secret: &[u8], issuer: &str) -> Result<Vec<u8>, RandomUnavailable> {
        self.key.seal(secret, &Self::owner(issuer))
    }

    pub fn open(&self, sealed: &[u8], issuer: &str) -> Option<Vec<u8>> {
        self.key.open(sealed, &Self::owner(issuer)).ok()
    }

    /// Opens a secret sealed before #142, tied to no issuer. The caller
    /// seals it again with [`ProviderSealer::seal`].
    pub fn open_unbound(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        self.key.open(sealed, Self::OWNER).ok()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// #142: a sign-in service's secret opens only for its own issuer; one
    /// sealed before that still opens the old way, to be sealed again.
    #[test]
    fn a_provider_secret_is_tied_to_its_issuer() {
        let sealer = ProviderSealer::new(Arc::new(SecretKey::random().unwrap()));
        let sealed = sealer
            .seal(b"client secret", "https://id.example.com")
            .unwrap();
        assert_eq!(
            sealer.open(&sealed, "https://id.example.com").as_deref(),
            Some(&b"client secret"[..])
        );
        assert_eq!(sealer.open(&sealed, "https://other.example.com"), None);
        assert_eq!(sealer.open_unbound(&sealed), None);
        let old = sealer
            .key
            .seal(b"old secret", ProviderSealer::OWNER)
            .unwrap();
        assert_eq!(sealer.open(&old, "https://id.example.com"), None);
        assert_eq!(
            sealer.open_unbound(&old).as_deref(),
            Some(&b"old secret"[..])
        );
    }

    #[test]
    fn tokens_are_long_and_never_repeat() {
        let first = new_token().unwrap();
        let second = new_token().unwrap();
        assert_eq!(first.len(), 64);
        assert_ne!(first, second);
    }

    #[test]
    fn invite_codes_are_16_letters_from_the_alphabet_and_never_repeat() {
        let first = invite_code().unwrap();
        assert_eq!(first.len(), INVITE_CODE_CHARS);
        assert!(first.bytes().all(|b| CODE_LETTERS.contains(&b)));
        assert_ne!(first, invite_code().unwrap());
        for _ in 0..200 {
            let code = invite_code().unwrap();
            assert!(code.bytes().all(|b| CODE_LETTERS.contains(&b)), "{code}");
        }
    }

    #[test]
    fn an_invite_code_is_shown_in_groups_of_four_and_read_back() {
        let code = invite_code().unwrap();
        let shown = invite_code_shown(&code);
        assert_eq!(shown.len(), 19);
        assert_eq!(shown.matches('-').count(), 3);
        assert_eq!(read_invite_code(&shown), Some(code));
    }

    #[test]
    fn typed_codes_are_read_forgivingly() {
        let want = Some("7K3DQ9XAM2PBHT4C".to_string());
        assert_eq!(read_invite_code("7k3d q9xa-m2pb ht4c"), want);
        assert_eq!(read_invite_code("  7K3D-Q9XA-M2PB-HT4C "), want);
        assert_eq!(
            read_invite_code("OOIL-0011-0011-0011"),
            Some("0011001100110011".to_string())
        );
    }

    #[test]
    fn malformed_invite_codes_are_not_read() {
        assert_eq!(read_invite_code(""), None);
        assert_eq!(read_invite_code("7K3D-Q9XA"), None);
        assert_eq!(read_invite_code("7K3D-Q9XA-M2PB-HT4C-0"), None);
        // U is not in the alphabet; neither is punctuation or non-ASCII.
        assert_eq!(read_invite_code("7K3D-Q9XA-M2PB-HT4U"), None);
        assert_eq!(read_invite_code("7K3D-Q9XA-M2PB-HT4!"), None);
        assert_eq!(read_invite_code("7K3D-Q9XA-M2PB-HT4\u{e9}"), None);
    }

    #[test]
    fn hex_matches_a_known_value() {
        assert_eq!(hex(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
    }

    #[test]
    fn a_sealed_secret_opens_only_with_the_same_key_and_owner() {
        let key = SecretKey::random().unwrap();
        let sealed = key.seal(b"two-factor secret", b"account 7").unwrap();

        assert_eq!(
            key.open(&sealed, b"account 7").unwrap(),
            b"two-factor secret"
        );
        assert_eq!(key.open(&sealed, b"account 8"), Err(CannotOpen));
        assert_eq!(
            SecretKey::random().unwrap().open(&sealed, b"account 7"),
            Err(CannotOpen)
        );

        let mut changed = sealed.clone();
        let last = changed.len() - 1;
        changed[last] ^= 1;
        assert_eq!(key.open(&changed, b"account 7"), Err(CannotOpen));
        assert_eq!(key.open(b"short", b"account 7"), Err(CannotOpen));
    }

    #[test]
    fn sealing_the_same_secret_twice_gives_different_results() {
        let key = SecretKey::random().unwrap();
        assert_ne!(
            key.seal(b"same", b"owner").unwrap(),
            key.seal(b"same", b"owner").unwrap()
        );
    }

    #[test]
    fn the_key_file_is_created_once_and_reused() {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempfile::tempdir().unwrap();
        let first = SecretKey::load_or_create(folder.path()).unwrap();
        let second = SecretKey::load_or_create(folder.path()).unwrap();
        assert_eq!(first.bytes, second.bytes);

        let mode = fs::metadata(folder.path().join(KEY_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_damaged_key_file_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join(KEY_FILE), b"too short").unwrap();
        assert!(matches!(
            SecretKey::load_or_create(folder.path()),
            Err(KeyError::WrongSize { .. })
        ));
    }

    #[test]
    fn a_widget_key_opens_only_for_its_own_tile() {
        let key = Arc::new(SecretKey::random().unwrap());
        let sealer = WidgetSealer::new(Arc::clone(&key));
        let sealed = sealer.seal(7, "abc123").unwrap();
        assert_eq!(sealer.open(7, &sealed).as_deref(), Some("abc123"));
        assert_eq!(sealer.open(8, &sealed), None);
        // A two-factor secret's seal never opens as a widget key.
        let second_step = key.seal(b"JBSWY3DP", b"second-step:7").unwrap();
        assert_eq!(sealer.open(7, &second_step), None);
        assert_eq!(format!("{sealer:?}"), "WidgetSealer(hidden)");
    }
}
