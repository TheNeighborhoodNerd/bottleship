//! The official plugin library (step 32, `s53`, `f111`).
//!
//! A list of plugins (`index.json`) and its Ed25519 signature
//! (`index.json.sig`, the signature's raw 64 bytes), next to the plugins'
//! zips. The list says each zip's SHA-256 and size. Bottleship checks the
//! signature with the key built in here before reading anything in the list,
//! and a zip's hash before opening it, so whoever serves the files never has
//! to be trusted.
//!
//! Bottleship asks the library only when an admin presses "Check the
//! library" or "Get": never on a schedule or at start.

pub mod built_in;

use rusqlite::OptionalExtension;
use serde::Deserialize;
use sha2::Digest;

use crate::fetch::{self, AppAddress, FetchError};

/// The keys a library list may be signed with (URL-safe base64, Ed25519),
/// each with who holds its private half. A list signed by any one of them
/// counts, so losing one key doesn't need an emergency release. Deferred:
/// image-only for now (2026-12-04, #427), so no list is signed and no
/// key custody is needed until the online library comes back. The private
/// halves are made on their holders' own computers and are never in this
/// repository.
pub const PUBLIC_KEYS: &[(&str, &str)] = &[
    // Made on dev-box on 2026-11-20. Deferred: image-only for now
    // (2026-12-04, #427); replace it before an online library is used.
    (
        "dev-box (to be replaced)",
        "LNNoR9IN8EVjl-XN8-M6xJpzl4u_9VQ-aaaXQIKo7Ss",
    ),
];
/// The list's format this Bottleship reads.
pub const FORMAT: u32 = 1;
const MAX_INDEX_BYTES: usize = 128 * 1024;
const MAX_PLUGINS: usize = 200;
/// The settings row holding the highest list number seen.
const SERIAL_SETTING: &str = "library_serial";
/// Downloads from the library may take longer than an app's answer.
const DOWNLOAD_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The signed list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    pub format: u32,
    /// Goes up with every list published. A list with a lower number than
    /// one this Bottleship has seen is refused (review, 2026-11-18): an old
    /// signed list can't be served again to hide fixes or offer old
    /// versions.
    pub serial: u64,
    pub made: String,
    pub plugins: Vec<Entry>,
}

/// One plugin in the list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub key: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// The zip's file name, next to the list.
    pub file: String,
    /// The zip's SHA-256, as hex.
    pub sha256: String,
    pub bytes: usize,
}

/// Why the library couldn't be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryRefused {
    /// The address setting isn't an https address.
    Address,
    /// Nothing answered, or not in time. Holds the reason.
    Unreachable(String),
    /// It answered, but not with the file (a status code).
    Status(u16),
    /// The list's signature doesn't check out: refused.
    BadSignature,
    /// A signed list older than one already seen: refused.
    Older,
    /// The list isn't one this Bottleship reads.
    Unreadable,
    /// No such plugin in the list.
    NotListed,
    /// A zip whose size or hash isn't what the signed list says: refused.
    WrongFile,
}

/// Whether any one of `public_keys` (URL-safe base64, Ed25519) signed
/// exactly these bytes.
pub(crate) fn signed_by_any(bytes: &[u8], signature: &[u8], public_keys: &[&str]) -> bool {
    use base64::Engine;
    public_keys.iter().any(|public_key| {
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(public_key)
            .is_ok_and(|key| {
                ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
                    .verify(bytes, signature)
                    .is_ok()
            })
    })
}

/// Keeps the highest list number seen in the settings row `setting`. False
/// for a list with a lower number than one seen before: an old one.
pub(crate) async fn is_newest(
    db: &crate::db::Db,
    setting: &str,
    serial: u64,
) -> Result<bool, crate::db::DbError> {
    let setting = setting.to_string();
    db.call(move |db| {
        let seen: Option<String> = db
            .prepare("SELECT value FROM settings WHERE key = ?1")?
            .query_row([&setting], |row| row.get(0))
            .optional()?;
        let seen: u64 = seen.and_then(|seen| seen.parse().ok()).unwrap_or(0);
        if serial < seen {
            return Ok(false);
        }
        if serial > seen {
            db.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value,
                     updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
                (&setting, serial.to_string()),
            )?;
        }
        Ok(true)
    })
    .await
}

/// Checks a list and its signature with `public_key` (URL-safe base64).
pub fn verify(index: &[u8], signature: &[u8], public_key: &str) -> Result<Index, LibraryRefused> {
    verify_any(index, signature, &[public_key])
}

/// Checks a list and its signature: it counts if any one of `public_keys`
/// (URL-safe base64) signed it.
pub fn verify_any(
    index: &[u8],
    signature: &[u8],
    public_keys: &[&str],
) -> Result<Index, LibraryRefused> {
    if !signed_by_any(index, signature, public_keys) {
        return Err(LibraryRefused::BadSignature);
    }
    let found: Index = serde_json::from_slice(index).map_err(|_| LibraryRefused::Unreadable)?;
    let plain =
        |text: &str, max: usize| text.chars().count() <= max && !text.chars().any(char::is_control);
    let names_ok = found.plugins.iter().all(|entry| {
        crate::theme::manifest::is_key(&entry.key)
            && !entry.name.trim().is_empty()
            && plain(&entry.name, crate::plugins::NAME_MAX)
            && !entry.version.trim().is_empty()
            && plain(&entry.version, crate::plugins::VERSION_MAX)
            && plain(&entry.description, crate::plugins::DESCRIPTION_MAX)
            && entry.file.len() <= 100
            && entry
                .file
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
            && !entry.file.contains("..")
            && entry.file.ends_with(".zip")
            && entry.sha256.len() == 64
            && entry.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
            && entry.bytes <= crate::plugins::MAX_PLUGIN_BYTES
    });
    if found.format != FORMAT || found.plugins.len() > MAX_PLUGINS || !names_ok {
        return Err(LibraryRefused::Unreadable);
    }
    Ok(found)
}

/// Checks a downloaded zip against its signed entry.
pub fn check_zip(entry: &Entry, bytes: &[u8]) -> Result<(), LibraryRefused> {
    let hash = crate::auth::hex(&sha2::Sha256::digest(bytes));
    if bytes.len() != entry.bytes || !hash.eq_ignore_ascii_case(&entry.sha256) {
        return Err(LibraryRefused::WrongFile);
    }
    Ok(())
}

/// Where the library is, and the keys it is checked with.
#[derive(Debug, Clone)]
pub struct Library {
    address: String,
    public_keys: Vec<String>,
    /// For tests: a certificate trusted instead of the system's.
    trusted: Option<Vec<u8>>,
}

impl Library {
    /// The library at `address` (from `BOTTLESHIP_LIBRARY_URL`).
    pub fn new(address: &str) -> Self {
        Self {
            address: address.trim_end_matches('/').to_string(),
            public_keys: PUBLIC_KEYS
                .iter()
                .map(|(_, key)| (*key).to_string())
                .collect(),
            trusted: None,
        }
    }

    /// Files at `address`, their list signed with any one of `public_keys`.
    pub(crate) fn with_keys(address: &str, public_keys: &[&str]) -> Self {
        Self {
            address: address.trim_end_matches('/').to_string(),
            public_keys: public_keys.iter().map(|key| (*key).to_string()).collect(),
            trusted: None,
        }
    }

    /// The keys its list may be signed with.
    pub(crate) fn keys(&self) -> Vec<&str> {
        self.public_keys.iter().map(String::as_str).collect()
    }

    /// A library signed with another key, served with a certificate trusted
    /// by its fingerprint. Only for tests (a pretend library).
    #[doc(hidden)]
    pub fn for_tests(address: &str, public_key: &str, trusted: Vec<u8>) -> Self {
        Self {
            address: address.trim_end_matches('/').to_string(),
            public_keys: vec![public_key.to_string()],
            trusted: Some(trusted),
        }
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    fn base(&self) -> Result<AppAddress, LibraryRefused> {
        AppAddress::parse_connection(&self.address)
            .filter(|address| address.secure)
            .ok_or(LibraryRefused::Address)
    }

    /// One file, up to `max` bytes; bigger is refused as `too_big`.
    pub(crate) async fn get(
        &self,
        file: &str,
        max: usize,
        too_big: LibraryRefused,
    ) -> Result<Vec<u8>, LibraryRefused> {
        self.get_within(file, max, too_big, DOWNLOAD_WAIT).await
    }

    /// [`Library::get`], given up on after `wait`.
    pub(crate) async fn get_within(
        &self,
        file: &str,
        max: usize,
        too_big: LibraryRefused,
        wait: std::time::Duration,
    ) -> Result<Vec<u8>, LibraryRefused> {
        let base = self.base()?;
        let path = ["/", file].concat();
        let asked = fetch::get_bytes(&base, &path, max, self.trusted.as_deref(), wait);
        match asked.await {
            Err(error) => Err(LibraryRefused::Unreachable(error_words(&error))),
            Ok((200, Some(bytes))) => Ok(bytes),
            Ok((200, None)) => Err(too_big),
            Ok((status, _)) => Err(LibraryRefused::Status(status)),
        }
    }

    /// "Check the library": the signed list.
    pub async fn check(&self, db: &crate::db::Db) -> Result<Index, LibraryRefused> {
        let index = self
            .get("index.json", MAX_INDEX_BYTES, LibraryRefused::Unreadable)
            .await?;
        let signature = self
            .get("index.json.sig", 1024, LibraryRefused::BadSignature)
            .await?;
        let found = verify_any(&index, &signature, &self.keys())?;
        let newest = is_newest(db, SERIAL_SETTING, found.serial)
            .await
            .map_err(|error| LibraryRefused::Unreachable(error.to_string()))?;
        if !newest {
            return Err(LibraryRefused::Older);
        }
        Ok(found)
    }

    /// "Get": one plugin's zip, checked against the signed list fetched again
    /// now (never one remembered from an earlier page).
    pub async fn get_plugin(
        &self,
        db: &crate::db::Db,
        key: &str,
    ) -> Result<(Entry, Vec<u8>), LibraryRefused> {
        let index = self.check(db).await?;
        let entry = index
            .plugins
            .iter()
            .find(|entry| entry.key == key)
            .ok_or(LibraryRefused::NotListed)?;
        let bytes = self
            .get(
                &entry.file,
                entry.bytes.saturating_add(1),
                LibraryRefused::WrongFile,
            )
            .await?;
        check_zip(entry, &bytes)?;
        Ok((entry.clone(), bytes))
    }
}

/// Whether version `a` is older than `b`, comparing dot-separated numbers
/// ("1.2.10" is newer than "1.2.9"). Versions that aren't plain numbers
/// aren't compared (`false`).
pub fn older(a: &str, b: &str) -> bool {
    let numbers = |text: &str| -> Option<Vec<u64>> {
        text.trim()
            .trim_start_matches('v')
            .split('.')
            .map(|part| part.parse().ok())
            .collect()
    };
    match (numbers(a), numbers(b)) {
        (Some(a), Some(b)) => a < b,
        _ => false,
    }
}

fn error_words(error: &FetchError) -> String {
    error.to_string()
}

/// Integrations that moved from the image into the library (step 45g,
/// `f142`), with their plugin files as the library has them. An install
/// that already used one keeps it: [`crate::auth::Auth::keep_moved_integrations`]
/// installs it at start-up as if from the library. Transmission moved once
/// a plugin's reads could post with a grant of their own (#59).
pub const MOVED: [MovedPlugin; 3] = [
    (
        "bazarr",
        [
            (
                "plugin.json",
                include_bytes!("../../library/bazarr/plugin.json"),
            ),
            (
                "integrations/bazarr.json",
                include_bytes!("../../library/bazarr/integrations/bazarr.json"),
            ),
        ],
    ),
    (
        "adguardhome",
        [
            (
                "plugin.json",
                include_bytes!("../../library/adguardhome/plugin.json"),
            ),
            (
                "integrations/adguardhome.json",
                include_bytes!("../../library/adguardhome/integrations/adguardhome.json"),
            ),
        ],
    ),
    (
        "transmission",
        [
            (
                "plugin.json",
                include_bytes!("../../library/transmission/plugin.json"),
            ),
            (
                "integrations/transmission.json",
                include_bytes!("../../library/transmission/integrations/transmission.json"),
            ),
        ],
    ),
];

/// A plugin's files as `(path, bytes)`, and its key.
pub type MovedPlugin = (&'static str, [(&'static str, &'static [u8]); 2]);

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use base64::Engine;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn signer() -> (Ed25519KeyPair, String) {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7u8; 32]).unwrap();
        let public =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
        (pair, public)
    }

    const LIST: &str = r#"{"format":1,"serial":1,"made":"2026-11-18T08:00:00Z","plugins":[{"key":"goals","name":"Goals","version":"1.0.0","file":"goals-1.0.0.zip","sha256":"0000000000000000000000000000000000000000000000000000000000000000","bytes":4}]}"#;

    #[test]
    fn a_list_counts_only_with_its_signature() {
        let (pair, public) = signer();
        let signature = pair.sign(LIST.as_bytes());
        assert_eq!(
            verify(LIST.as_bytes(), signature.as_ref(), &public)
                .unwrap()
                .plugins
                .len(),
            1
        );
        // Changed by one byte, signed by another key, or no signature.
        let changed = LIST.replace("1.0.0\"", "1.0.1\"");
        assert_eq!(
            verify(changed.as_bytes(), signature.as_ref(), &public),
            Err(LibraryRefused::BadSignature)
        );
        let built_in: Vec<&str> = PUBLIC_KEYS.iter().map(|(_, key)| *key).collect();
        assert_eq!(
            verify_any(LIST.as_bytes(), signature.as_ref(), &built_in),
            Err(LibraryRefused::BadSignature)
        );
        assert_eq!(
            verify(LIST.as_bytes(), b"", &public),
            Err(LibraryRefused::BadSignature)
        );
    }

    #[test]
    fn a_signed_list_still_has_to_make_sense() {
        let (pair, public) = signer();
        for bad in [
            LIST.replace("goals-1.0.0.zip", "../etc/passwd.zip"),
            LIST.replace("\"format\":1", "\"format\":2"),
            LIST.replace("\"bytes\":4", "\"bytes\":999999999"),
            LIST.replace("\"made\"", "\"run\":1,\"made\""),
            LIST.replace("\"name\":\"Goals\"", "\"name\":\"Go\\u0007als\""),
            LIST.replace("\"version\":\"1.0.0\"", "\"version\":\"\""),
            LIST.replace(",\"serial\":1", ""),
        ] {
            let signature = pair.sign(bad.as_bytes());
            assert_eq!(
                verify(bad.as_bytes(), signature.as_ref(), &public),
                Err(LibraryRefused::Unreadable),
                "{bad}"
            );
        }
    }

    #[test]
    fn any_one_trusted_key_is_enough() {
        let (pair, public) = signer();
        let backup = Ed25519KeyPair::from_seed_unchecked(&[9u8; 32]).unwrap();
        let backup_public =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(backup.public_key().as_ref());
        let both = [public.as_str(), backup_public.as_str()];
        for signer in [&pair, &backup] {
            let signature = signer.sign(LIST.as_bytes());
            assert!(verify_any(LIST.as_bytes(), signature.as_ref(), &both).is_ok());
        }
        // A key that isn't on the list, a broken key, or no keys at all.
        let stranger = Ed25519KeyPair::from_seed_unchecked(&[3u8; 32]).unwrap();
        let signature = stranger.sign(LIST.as_bytes());
        assert_eq!(
            verify_any(LIST.as_bytes(), signature.as_ref(), &both),
            Err(LibraryRefused::BadSignature)
        );
        let signature = pair.sign(LIST.as_bytes());
        assert_eq!(
            verify_any(
                LIST.as_bytes(),
                signature.as_ref(),
                &["not base64!", &backup_public]
            ),
            Err(LibraryRefused::BadSignature)
        );
        assert_eq!(
            verify_any(LIST.as_bytes(), signature.as_ref(), &[]),
            Err(LibraryRefused::BadSignature)
        );
    }

    #[test]
    fn the_built_in_keys_are_real_and_different_ed25519_keys() {
        use base64::Engine;
        assert!(!PUBLIC_KEYS.is_empty());
        for (holder, key) in PUBLIC_KEYS {
            let key = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(key)
                .unwrap();
            assert_eq!(key.len(), 32, "{holder}");
        }
        let mut keys: Vec<&str> = PUBLIC_KEYS.iter().map(|(_, key)| *key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), PUBLIC_KEYS.len());
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(older("1.2.9", "1.2.10"));
        assert!(older("1.0", "1.0.1"));
        assert!(!older("2.0.0", "1.9.9"));
        assert!(!older("1.0.0", "1.0.0"));
        assert!(!older("beta", "1.0.0"));
    }

    #[test]
    fn a_zip_must_be_the_one_the_list_says() {
        let entry = Entry {
            key: "goals".into(),
            name: "Goals".into(),
            version: "1".into(),
            description: String::new(),
            file: "goals.zip".into(),
            sha256: crate::auth::hex(&sha2::Sha256::digest(b"zip!")),
            bytes: 4,
        };
        assert_eq!(check_zip(&entry, b"zip!"), Ok(()));
        assert_eq!(check_zip(&entry, b"zip?"), Err(LibraryRefused::WrongFile));
        assert_eq!(check_zip(&entry, b"zip!!"), Err(LibraryRefused::WrongFile));
    }
}
