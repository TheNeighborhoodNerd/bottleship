//! Passkey approval of permission changes (#610). The public keys come from
//! the host's side only (`GHOSTSHIP_PASSKEY`, `ghostship passkey add`), so
//! Bottleship can't swap them. Ghostship checks each signature itself.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use data_encoding::{BASE64URL_NOPAD, HEXLOWER};
use ghostship_proto::passkey::{Approval, Key, MAX_KEYS, Public, challenge};
use ring::signature::{self, RsaPublicKeyComponents, UnparsedPublicKey};
use sha2::{Digest, Sha256};

/// Keys added with `ghostship passkey add`, one line each.
const KEYS_FILE: &str = "passkeys";
/// The one-time number the next approval must name.
const ONCE_FILE: &str = "passkey-once";

/// Set in the authenticator data: someone touched it, and was checked (PIN,
/// fingerprint, face).
const PRESENT: u8 = 0x01;
const VERIFIED: u8 = 0x04;

/// `GHOSTSHIP_PASSKEY`: keys separated by commas. A wrong one stops
/// Ghostship, like an unknown allow word.
pub fn from_env() -> Result<Vec<String>, String> {
    lines(&std::env::var("GHOSTSHIP_PASSKEY").unwrap_or_default())
}

fn lines(text: &str) -> Result<Vec<String>, String> {
    let mut keys: Vec<String> = Vec::new();
    for line in text.split(',').map(str::trim).filter(|l| !l.is_empty()) {
        if Key::parse(line).is_none() {
            return Err("GHOSTSHIP_PASSKEY has a key this Ghostship can't read: copy the whole pk1: line from Bottleship".to_string());
        }
        if !keys.iter().any(|k| k == line) {
            keys.push(line.to_string());
        }
    }
    if keys.len() > MAX_KEYS {
        return Err(format!("GHOSTSHIP_PASSKEY has more than {MAX_KEYS} keys"));
    }
    Ok(keys)
}

fn added(data: &Path) -> Vec<String> {
    std::fs::read_to_string(data.join(KEYS_FILE))
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| Key::parse(line).is_some())
        .take(MAX_KEYS)
        .map(str::to_string)
        .collect()
}

/// Every key this host accepts.
pub fn keys(data: &Path) -> Vec<String> {
    let mut keys = from_env().unwrap_or_default();
    for key in added(data) {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

fn save(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = path.with_extension("part");
    match std::fs::remove_file(&part) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&part)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&part, path)
}

/// `ghostship passkey add <line>`.
pub fn add(data: &Path, line: &str) -> Result<(), String> {
    let line = line.trim();
    if Key::parse(line).is_none() {
        return Err("That isn't a whole pk1: line. Copy it from Bottleship.".to_string());
    }
    let mut keys = added(data);
    if !keys.iter().any(|k| k == line) {
        keys.push(line.to_string());
    }
    if keys.len() > MAX_KEYS {
        return Err(format!(
            "This host already holds {MAX_KEYS} passkeys: run ghostship passkey forget first."
        ));
    }
    save(&data.join(KEYS_FILE), &(keys.join("\n") + "\n")).map_err(|error| error.to_string())
}

/// `ghostship passkey forget`: the added keys go; `GHOSTSHIP_PASSKEY` stays.
pub fn forget(data: &Path) -> Result<(), String> {
    crate::self_update::drop_copy(data, KEYS_FILE);
    match std::fs::remove_file(data.join(KEYS_FILE)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
        _ => Ok(()),
    }
}

fn fresh(data: &Path) -> Option<String> {
    let random = ghostship_proto::random_bytes().ok()?;
    let once = HEXLOWER.encode(&random);
    save(&data.join(ONCE_FILE), &once).ok()?;
    Some(once)
}

/// The number the next approval must name, made if there is none. `None`
/// without a key (nothing to approve with) or if it can't be kept.
pub fn once(data: &Path) -> Option<String> {
    if keys(data).is_empty() {
        return None;
    }
    std::fs::read_to_string(data.join(ONCE_FILE))
        .ok()
        .filter(|once| once.len() == 64)
        .or_else(|| fresh(data))
}

fn signed_by(public: &Public, message: &[u8], signature: &[u8]) -> bool {
    match public {
        Public::Es256(point) => UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_ASN1, point)
            .verify(message, signature)
            .is_ok(),
        Public::Ed25519(key) => UnparsedPublicKey::new(&signature::ED25519, key)
            .verify(message, signature)
            .is_ok(),
        Public::Rs256(n, e) => RsaPublicKeyComponents { n, e }
            .verify(&signature::RSA_PKCS1_2048_8192_SHA256, message, signature)
            .is_ok(),
    }
}

#[derive(serde::Deserialize)]
struct ClientData {
    r#type: String,
    challenge: String,
    origin: String,
    #[serde(default, rename = "crossOrigin")]
    cross_origin: bool,
}

/// Whether one of `keys` approved exactly this list, for this host, with
/// this one-time number.
fn verify(
    keys: &[String],
    machine: &str,
    once: &str,
    allowed: &[String],
    approval: &Approval,
) -> Result<(), &'static str> {
    const BAD: &str = "the passkey's answer couldn't be read";
    let decode = |text: &str| {
        (text.len() <= 8192)
            .then(|| BASE64URL_NOPAD.decode(text.as_bytes()).ok())
            .flatten()
            .ok_or(BAD)
    };
    let authenticator = decode(&approval.authenticator_data)?;
    let client = decode(&approval.client_data)?;
    let signature = decode(&approval.signature)?;
    let said: ClientData = serde_json::from_slice(&client).map_err(|_| BAD)?;
    if said.r#type != "webauthn.get" || said.cross_origin {
        return Err(BAD);
    }
    if said.challenge != BASE64URL_NOPAD.encode(&challenge(machine, once, allowed)) {
        return Err(
            "that approval was for something else, or was used already: reload the page and try again",
        );
    }
    let (Some(rp), Some(flags)) = (authenticator.get(..32), authenticator.get(32)) else {
        return Err(BAD);
    };
    if flags & PRESENT == 0 || flags & VERIFIED == 0 {
        return Err("the passkey didn't check who you are");
    }
    let mut message = authenticator.clone();
    message.extend_from_slice(&Sha256::digest(&client));
    let ours = keys.iter().filter_map(|line| Key::parse(line)).any(|key| {
        rp == Sha256::digest(key.domain.as_bytes()).as_slice()
            && said.origin == format!("https://{}", key.domain)
            && signed_by(&key.public, &message, &signature)
    });
    ours.then_some(())
        .ok_or("this host doesn't know that passkey: add it with ghostship passkey add")
}

/// Checks an approval and uses up its number, so it works once.
pub fn approve(
    data: &Path,
    machine: &str,
    allowed: &[String],
    approval: &Approval,
) -> Result<(), &'static str> {
    let keys = keys(data);
    let Some(once) = once(data) else {
        return Err("this host has no passkey: add one with ghostship passkey add");
    };
    verify(&keys, machine, &once, allowed, approval)?;
    fresh(data)
        .map(|_| ())
        .ok_or("the one-time number couldn't be saved")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn approval(pair: &Ed25519KeyPair, challenge: &[u8], domain: &str, flags: u8) -> Approval {
        let mut authenticator = Sha256::digest(domain.as_bytes()).to_vec();
        authenticator.push(flags);
        authenticator.extend([0; 4]);
        let client = format!(
            r#"{{"type":"webauthn.get","challenge":"{}","origin":"https://{domain}"}}"#,
            BASE64URL_NOPAD.encode(challenge)
        );
        let mut message = authenticator.clone();
        message.extend_from_slice(&Sha256::digest(client.as_bytes()));
        Approval {
            authenticator_data: BASE64URL_NOPAD.encode(&authenticator),
            client_data: BASE64URL_NOPAD.encode(client.as_bytes()),
            signature: BASE64URL_NOPAD.encode(pair.sign(&message).as_ref()),
        }
    }

    #[test]
    fn only_this_list_host_number_and_passkey_pass() {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[5; 32]).ok();
        let other = Ed25519KeyPair::from_seed_unchecked(&[6; 32]).ok();
        let (Some(pair), Some(other)) = (pair, other) else {
            return;
        };
        let keys = vec![
            Key {
                domain: "ship.example.com".to_string(),
                public: Public::Ed25519(pair.public_key().as_ref().to_vec()),
            }
            .line(),
        ];
        let list = vec!["stats".to_string(), "logs".to_string()];
        let asked = challenge("m1", "n1", &list);
        let good = approval(&pair, &asked, "ship.example.com", PRESENT | VERIFIED);
        assert!(verify(&keys, "m1", "n1", &list, &good).is_ok());
        assert!(verify(&keys, "m2", "n1", &list, &good).is_err());
        assert!(verify(&keys, "m1", "n2", &list, &good).is_err());
        assert!(verify(&keys, "m1", "n1", &["stats".to_string()], &good).is_err());
        for bad in [
            approval(&other, &asked, "ship.example.com", PRESENT | VERIFIED),
            approval(&pair, &asked, "evil.example.com", PRESENT | VERIFIED),
            approval(&pair, &asked, "ship.example.com", PRESENT),
        ] {
            assert!(verify(&keys, "m1", "n1", &list, &bad).is_err());
        }
    }
}
