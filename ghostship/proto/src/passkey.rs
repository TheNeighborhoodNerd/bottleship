//! A passkey that may approve permission changes (#610). The host is given
//! the public half on its own side; Bottleship only passes signatures on.
//! What is signed names one host, one one-time number and one allow list.

use data_encoding::BASE64URL_NOPAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Listed in `Hello.features` by a Ghostship that checks passkey approvals.
pub const FEATURE_PASSKEY: &str = "passkey";

/// The most keys one host holds, and the most one key's line may be.
pub const MAX_KEYS: usize = 16;
pub const MAX_KEY_LINE: usize = 1024;

/// A public key, in the three kinds passkeys are made with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Public {
    /// An uncompressed P-256 point (65 bytes).
    Es256(Vec<u8>),
    /// Modulus and exponent.
    Rs256(Vec<u8>, Vec<u8>),
    Ed25519(Vec<u8>),
}

/// One `pk1:` line: the domain the passkey was made for, and its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub domain: String,
    pub public: Public,
}

fn domain_ok(domain: &str) -> bool {
    !domain.is_empty()
        && domain.len() <= 253
        && domain
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
}

impl Key {
    /// The line for the start command: letters, digits and `.-_:` only, so
    /// it needs no quoting.
    pub fn line(&self) -> String {
        let part = |bytes: &[u8]| BASE64URL_NOPAD.encode(bytes);
        let rest = match &self.public {
            Public::Es256(point) => format!("es256:{}", part(point)),
            Public::Rs256(n, e) => format!("rs256:{}:{}", part(n), part(e)),
            Public::Ed25519(key) => format!("ed25519:{}", part(key)),
        };
        format!("pk1:{}:{rest}", self.domain)
    }

    pub fn parse(line: &str) -> Option<Self> {
        if line.len() > MAX_KEY_LINE {
            return None;
        }
        let mut parts = line.split(':');
        if parts.next() != Some("pk1") {
            return None;
        }
        let domain = parts.next().filter(|domain| domain_ok(domain))?;
        let kind = parts.next()?;
        let mut bytes = || BASE64URL_NOPAD.decode(parts.next()?.as_bytes()).ok();
        let public = match kind {
            "es256" => Public::Es256(bytes().filter(|p| p.len() == 65 && p.first() == Some(&4))?),
            "rs256" => {
                let n = bytes().filter(|n| (256..=1024).contains(&n.len()))?;
                let e = bytes().filter(|e| (1..=8).contains(&e.len()))?;
                Public::Rs256(n, e)
            }
            "ed25519" => Public::Ed25519(bytes().filter(|k| k.len() == 32)?),
            _ => return None,
        };
        parts.next().is_none().then(|| Self {
            domain: domain.to_string(),
            public,
        })
    }
}

/// What the browser is asked to sign (before base64): the host's id, its
/// one-time number and the list, each with its length, so no two different
/// requests read the same.
pub fn challenge(machine: &str, once: &str, allowed: &[String]) -> [u8; 32] {
    let mut words: Vec<&str> = allowed.iter().map(String::as_str).collect();
    words.sort_unstable();
    words.dedup();
    let mut hash = Sha256::new();
    for part in ["bottleship-allow-v1", machine, once]
        .into_iter()
        .chain(words)
    {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part.as_bytes());
    }
    hash.finalize().into()
}

/// The browser's answer, each part as it gave it (base64url).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub authenticator_data: String,
    pub client_data: String,
    pub signature: String,
}

/// A new allow list approved with a passkey.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovedRequest {
    pub id: u64,
    pub at: i64,
    pub allowed: Vec<String>,
    pub approval: Approval,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_line_reads_back() {
        let mut point = vec![4];
        point.extend([7; 64]);
        let key = Key {
            domain: "ship.example.com".to_string(),
            public: Public::Es256(point),
        };
        assert_eq!(Key::parse(&key.line()), Some(key.clone()));
        assert_eq!(Key::parse(&format!("{}:more", key.line())), None);
        assert_eq!(Key::parse("pk1:Ship Example:es256:AAAA"), None);
    }

    #[test]
    fn the_challenge_names_host_number_and_list() {
        let list = |words: &[&str]| words.iter().map(ToString::to_string).collect::<Vec<_>>();
        let first = challenge("m1", "n1", &list(&["stats", "logs"]));
        assert_eq!(first, challenge("m1", "n1", &list(&["logs", "stats"])));
        for other in [
            challenge("m2", "n1", &list(&["stats", "logs"])),
            challenge("m1", "n2", &list(&["stats", "logs"])),
            challenge("m1", "n1", &list(&["stats"])),
            challenge("m1", "n1", &list(&["statslogs"])),
        ] {
            assert_ne!(first, other);
        }
    }
}
