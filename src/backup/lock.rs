//! The lock on a backup: every backup is locked with the admin's passphrase
//! (2026-11-14: "always lock"), because it holds the key file and every
//! password hash.
//!
//! How it works, from the outside in:
//!
//! 1. The passphrase is stretched into a 32-byte key with Argon2id (slow on
//!    purpose, so guessing passphrases from a stolen backup is slow too).
//!    The salt and settings are written at the start of the file.
//! 2. Each backup gets its own key, made from that one and a random value
//!    stored in the file, so no two backups share a key.
//! 3. The contents are locked in pieces of 1 MiB with ChaCha20-Poly1305.
//!    Each piece is numbered and the last one is marked as last, so a backup
//!    that was cut short, reordered or changed is refused, never half read.
//!    (This is the "STREAM" construction.)
//!
//! Only packages Bottleship already has are used.

use std::fmt;
use std::io::{self, Read, Write};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::auth::{RandomUnavailable, random_bytes};

/// The first bytes of every Bottleship backup.
pub const MAGIC: &[u8; 8] = b"BTLSBK01";
/// Size of one locked piece, before locking.
const PIECE: usize = 1024 * 1024;
const TAG: usize = 16;
const SALT: usize = 16;
const FILE_SALT: usize = 32;
/// Magic, then the Argon2 settings (three numbers), then both salts.
pub const HEADER_LEN: usize = MAGIC.len() + 12 + SALT + FILE_SALT;
/// Shortest passphrase accepted. Longer than a password's minimum: a stolen
/// backup can be guessed at offline, with no limit on tries.
pub const MIN_PASSPHRASE_CHARS: usize = 12;
/// Longest passphrase, in bytes (stretching is slow by design).
pub const MAX_PASSPHRASE_BYTES: usize = 1024;

/// How hard the passphrase is stretched: 64 MiB of memory, 3 passes. Stated
/// here so a library update can't change it; each backup records its own.
const STRETCH: Stretch = Stretch {
    memory_kib: 64 * 1024,
    passes: 3,
    lanes: 1,
};
/// The most a backup file may ask for when it is opened, so a made-up file
/// can't make Bottleship use more memory than a small Raspberry Pi has to spare
/// (it is asked for before the passphrase can be checked). Twice what
/// Bottleship itself uses, so a later Bottleship can still raise [`STRETCH`] a little.
const MOST_MEMORY_KIB: u32 = 128 * 1024;
const MOST_PASSES: u32 = 6;
const MOST_LANES: u32 = 4;
// Bottleship must always be able to open its own backups.
const _: () = assert!(
    STRETCH.memory_kib <= MOST_MEMORY_KIB
        && STRETCH.passes <= MOST_PASSES
        && STRETCH.lanes <= MOST_LANES
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stretch {
    memory_kib: u32,
    passes: u32,
    lanes: u32,
}

/// Why a backup couldn't be opened.
#[derive(Debug)]
pub enum LockError {
    /// Not a Bottleship backup at all.
    NotABackup,
    /// The passphrase is wrong, or the file was changed.
    WrongPassphraseOrDamaged,
    /// The file ends before its last piece.
    CutShort,
    Random,
    Io(io::Error),
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotABackup => write!(f, "this file is not a Bottleship backup"),
            Self::WrongPassphraseOrDamaged => write!(
                f,
                "the passphrase is wrong, or the backup file was changed or damaged"
            ),
            Self::CutShort => write!(
                f,
                "the backup file is incomplete (cut short while being copied or saved)"
            ),
            Self::Random => write!(f, "the system's random number source is not working"),
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for LockError {}

impl From<io::Error> for LockError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<RandomUnavailable> for LockError {
    fn from(_: RandomUnavailable) -> Self {
        Self::Random
    }
}

/// The passphrase, stretched: what Bottleship keeps (sealed with the key file) so
/// scheduled backups can be locked with no admin there.
#[derive(Clone, PartialEq, Eq)]
pub struct BackupKey {
    stretch: Stretch,
    salt: [u8; SALT],
    key: [u8; 32],
}

// Wiped from memory when dropped (#142).
impl Drop for BackupKey {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.key);
        zeroize::Zeroize::zeroize(&mut self.salt);
    }
}

impl fmt::Debug for BackupKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BackupKey(hidden)")
    }
}

impl BackupKey {
    /// Stretches a new passphrase, with a new salt. Slow (about a second):
    /// run it off the main thread.
    pub fn from_new_passphrase(passphrase: &str) -> Result<Self, LockError> {
        let salt = random_bytes::<SALT>()?;
        stretch(passphrase, STRETCH, salt)
    }

    /// Kept form: settings, salt, key. Sealed with the key file before it is
    /// stored.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + SALT + 32);
        out.extend_from_slice(&self.stretch_bytes());
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&self.key);
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != 12 + SALT + 32 {
            return None;
        }
        let stretch = read_stretch(bytes.get(..12)?)?;
        Some(Self {
            stretch,
            salt: bytes.get(12..12 + SALT)?.try_into().ok()?,
            key: bytes.get(12 + SALT..)?.try_into().ok()?,
        })
    }

    fn stretch_bytes(&self) -> [u8; 12] {
        let mut out = [0u8; 12];
        out[..4].copy_from_slice(&self.stretch.memory_kib.to_be_bytes());
        out[4..8].copy_from_slice(&self.stretch.passes.to_be_bytes());
        out[8..].copy_from_slice(&self.stretch.lanes.to_be_bytes());
        out
    }

    /// The key for one backup file.
    fn for_file(&self, file_salt: &[u8]) -> Result<ChaCha20Poly1305, LockError> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key)
            .map_err(|_| LockError::WrongPassphraseOrDamaged)?;
        mac.update(b"bottleship backup file key v1");
        mac.update(file_salt);
        let key: [u8; 32] = mac.finalize().into_bytes().into();
        Ok(ChaCha20Poly1305::new(&Key::from(key)))
    }
}

fn read_stretch(bytes: &[u8]) -> Option<Stretch> {
    let number = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let stretch = Stretch {
        memory_kib: number(0)?,
        passes: number(4)?,
        lanes: number(8)?,
    };
    let sensible = (1..=MOST_MEMORY_KIB).contains(&stretch.memory_kib)
        && (1..=MOST_PASSES).contains(&stretch.passes)
        && (1..=MOST_LANES).contains(&stretch.lanes);
    sensible.then_some(stretch)
}

fn stretch(passphrase: &str, how: Stretch, salt: [u8; SALT]) -> Result<BackupKey, LockError> {
    let params = Params::new(how.memory_kib, how.passes, how.lanes, Some(32))
        .map_err(|_| LockError::NotABackup)?;
    let mut key = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), &salt, &mut key)
        .map_err(|_| LockError::WrongPassphraseOrDamaged)?;
    Ok(BackupKey {
        stretch: how,
        salt,
        key,
    })
}

/// A passphrase that breaks a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassphraseRefused {
    TooShort,
    TooLong,
}

pub fn check_new_passphrase(passphrase: &str) -> Result<(), PassphraseRefused> {
    if passphrase.len() > MAX_PASSPHRASE_BYTES {
        return Err(PassphraseRefused::TooLong);
    }
    if passphrase.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(PassphraseRefused::TooShort);
    }
    Ok(())
}

/// The nonce for piece number `count`; the last piece is marked, so a file
/// cut off at a piece boundary is still caught.
fn nonce(count: u64, last: bool) -> Nonce {
    let mut bytes = [0u8; 12];
    bytes[..8].copy_from_slice(&count.to_be_bytes());
    bytes[8] = u8::from(last);
    Nonce::from(bytes)
}

/// Writes a locked backup: whatever is written to it goes out locked, in
/// pieces. Call [`Locking::finish`] at the end, or the file is incomplete
/// (and will be refused when opened).
pub struct Locking<W: Write> {
    out: W,
    cipher: ChaCha20Poly1305,
    header: [u8; HEADER_LEN],
    waiting: Vec<u8>,
    count: u64,
}

impl<W: Write> Locking<W> {
    pub fn start(mut out: W, key: &BackupKey) -> Result<Self, LockError> {
        let file_salt = random_bytes::<FILE_SALT>()?;
        let mut header = [0u8; HEADER_LEN];
        let mut at = 0;
        for part in [
            &MAGIC[..],
            &key.stretch_bytes(),
            &key.salt[..],
            &file_salt[..],
        ] {
            header[at..at + part.len()].copy_from_slice(part);
            at += part.len();
        }
        out.write_all(&header)?;
        Ok(Self {
            out,
            cipher: key.for_file(&file_salt)?,
            header,
            waiting: Vec::with_capacity(PIECE),
            count: 0,
        })
    }

    fn send_piece(&mut self, last: bool) -> io::Result<()> {
        let locked = self
            .cipher
            .encrypt(
                &nonce(self.count, last),
                Payload {
                    msg: &self.waiting,
                    aad: &self.header,
                },
            )
            .map_err(|_| io::Error::other("locking failed"))?;
        self.out.write_all(&[u8::from(last)])?;
        let len = u32::try_from(locked.len()).map_err(io::Error::other)?;
        self.out.write_all(&len.to_be_bytes())?;
        self.out.write_all(&locked)?;
        self.waiting.clear();
        self.count += 1;
        Ok(())
    }

    /// Locks what is left as the last piece and gives back the file.
    pub fn finish(mut self) -> io::Result<W> {
        self.send_piece(true)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for Locking<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let room = PIECE - self.waiting.len();
        let take = bytes.len().min(room);
        self.waiting
            .extend_from_slice(bytes.get(..take).unwrap_or_default());
        if self.waiting.len() == PIECE {
            self.send_piece(false)?;
        }
        Ok(take)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// Reads a locked backup's header: what is needed to ask for the passphrase.
pub struct Opening<R: Read> {
    input: R,
    header: [u8; HEADER_LEN],
    stretch: Stretch,
}

impl<R: Read> Opening<R> {
    pub fn start(mut input: R) -> Result<Self, LockError> {
        let mut header = [0u8; HEADER_LEN];
        input.read_exact(&mut header).map_err(|error| {
            if error.kind() == io::ErrorKind::UnexpectedEof {
                LockError::NotABackup
            } else {
                LockError::Io(error)
            }
        })?;
        if header.get(..MAGIC.len()) != Some(&MAGIC[..]) {
            return Err(LockError::NotABackup);
        }
        let stretch = header
            .get(MAGIC.len()..MAGIC.len() + 12)
            .and_then(read_stretch)
            .ok_or(LockError::NotABackup)?;
        Ok(Self {
            input,
            header,
            stretch,
        })
    }

    /// Unlocks with the passphrase. Slow (the stretching); a wrong
    /// passphrase shows up on the first piece, which this reads at once.
    pub fn unlock(self, passphrase: &str) -> Result<Unlocked<R>, LockError> {
        let at = MAGIC.len() + 12;
        let salt: [u8; SALT] = self
            .header
            .get(at..at + SALT)
            .and_then(|salt| salt.try_into().ok())
            .ok_or(LockError::NotABackup)?;
        let key = stretch(passphrase, self.stretch, salt)?;
        self.unlock_with(&key)
    }

    /// Unlocks with a kept key (for checking a scheduled backup).
    pub fn unlock_with(self, key: &BackupKey) -> Result<Unlocked<R>, LockError> {
        let file_salt = self
            .header
            .get(HEADER_LEN - FILE_SALT..)
            .ok_or(LockError::NotABackup)?;
        let cipher = key.for_file(file_salt)?;
        let mut unlocked = Unlocked {
            input: self.input,
            cipher,
            header: self.header,
            piece: Vec::new(),
            at: 0,
            count: 0,
            done: false,
        };
        unlocked.next_piece()?;
        Ok(unlocked)
    }
}

/// The contents of a backup, unlocked piece by piece as they are read.
/// Reading fails (never quietly ends) if the file is damaged or cut short.
pub struct Unlocked<R: Read> {
    input: R,
    cipher: ChaCha20Poly1305,
    header: [u8; HEADER_LEN],
    piece: Vec<u8>,
    at: usize,
    count: u64,
    done: bool,
}

impl<R: Read> Unlocked<R> {
    fn next_piece(&mut self) -> Result<(), LockError> {
        let mut head = [0u8; 5];
        self.input.read_exact(&mut head).map_err(cut_short)?;
        let last = match head[0] {
            0 => false,
            1 => true,
            _ => return Err(LockError::WrongPassphraseOrDamaged),
        };
        let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        if !(TAG..=PIECE + TAG).contains(&len) {
            return Err(LockError::WrongPassphraseOrDamaged);
        }
        let mut locked = vec![0u8; len];
        self.input.read_exact(&mut locked).map_err(cut_short)?;
        self.piece = self
            .cipher
            .decrypt(
                &nonce(self.count, last),
                Payload {
                    msg: &locked,
                    aad: &self.header,
                },
            )
            .map_err(|_| LockError::WrongPassphraseOrDamaged)?;
        self.at = 0;
        self.count += 1;
        if last {
            // Nothing may follow the last piece.
            let mut more = [0u8; 1];
            if self.input.read(&mut more)? != 0 {
                return Err(LockError::WrongPassphraseOrDamaged);
            }
            self.done = true;
        }
        Ok(())
    }
}

fn cut_short(error: io::Error) -> LockError {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        LockError::CutShort
    } else {
        LockError::Io(error)
    }
}

impl<R: Read> Read for Unlocked<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.at == self.piece.len() {
            if self.done {
                return Ok(0);
            }
            self.next_piece().map_err(|error| match error {
                LockError::Io(error) => error,
                other => io::Error::new(io::ErrorKind::InvalidData, other),
            })?;
        }
        let left = self.piece.get(self.at..).unwrap_or_default();
        let take = left.len().min(out.len());
        out[..take].copy_from_slice(left.get(..take).unwrap_or_default());
        self.at += take;
        Ok(take)
    }
}

/// Lowered stretching for tests, so they don't each take a second.
#[cfg(test)]
pub fn quick_key(passphrase: &str) -> BackupKey {
    let quick = Stretch {
        memory_kib: 64,
        passes: 1,
        lanes: 1,
    };
    stretch(passphrase, quick, [7u8; SALT]).unwrap_or_else(|_| unreachable!())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn lock(key: &BackupKey, contents: &[u8]) -> Vec<u8> {
        let mut locking = Locking::start(Vec::new(), key).unwrap();
        locking.write_all(contents).unwrap();
        locking.finish().unwrap()
    }

    fn open(file: &[u8], passphrase: &str) -> Result<Vec<u8>, String> {
        let mut unlocked = Opening::start(file)
            .map_err(|e| e.to_string())?
            .unlock(passphrase)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        unlocked.read_to_end(&mut out).map_err(|e| e.to_string())?;
        Ok(out)
    }

    #[test]
    fn what_is_locked_comes_back_with_the_passphrase_only() {
        let key = quick_key("correct horse battery staple");
        // Empty, one piece, exactly one piece, and several.
        for size in [0, 10, PIECE, PIECE * 2 + 5] {
            let contents: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            let file = lock(&key, &contents);
            assert!(
                !file
                    .windows(16)
                    .any(|w| contents.len() > 16 && w == &contents[..16])
            );
            assert_eq!(
                open(&file, "correct horse battery staple").unwrap(),
                contents
            );
            assert!(open(&file, "correct horse battery stapl").is_err());
        }
    }

    #[test]
    fn a_changed_or_cut_or_extended_backup_is_refused() {
        let key = quick_key("correct horse battery staple");
        let contents = vec![42u8; PIECE + 100];
        let file = lock(&key, &contents);
        let pass = "correct horse battery staple";

        // One byte changed, anywhere after the header.
        let mut changed = file.clone();
        let middle = changed.len() / 2;
        changed[middle] ^= 1;
        assert!(open(&changed, pass).is_err());

        // Cut short, both inside a piece and right after a whole piece.
        for cut in [file.len() - 1, HEADER_LEN + 5 + PIECE + TAG] {
            let error = open(&file[..cut], pass).unwrap_err();
            assert!(error.contains("incomplete"), "{error}");
        }

        // Something added after the end.
        let mut longer = file.clone();
        longer.push(0);
        assert!(open(&longer, pass).is_err());

        // Not a backup at all.
        assert!(
            open(b"PK\x03\x04 a zip", pass)
                .unwrap_err()
                .contains("not a Bottleship backup")
        );
    }

    #[test]
    fn two_backups_with_the_same_key_differ() {
        let key = quick_key("correct horse battery staple");
        assert_ne!(lock(&key, b"same"), lock(&key, b"same"));
    }

    #[test]
    fn a_kept_key_opens_its_backups_and_survives_being_stored() {
        let key = quick_key("correct horse battery staple");
        let kept = BackupKey::from_bytes(&key.to_bytes()).unwrap();
        assert_eq!(kept, key);
        let file = lock(&key, b"hello");
        let mut out = Vec::new();
        Opening::start(&file[..])
            .unwrap()
            .unlock_with(&kept)
            .unwrap()
            .read_to_end(&mut out)
            .unwrap();
        assert_eq!(out, b"hello");
    }

    #[test]
    fn a_file_asking_for_huge_stretching_is_refused() {
        let key = quick_key("p");
        let mut file = lock(&key, b"x");
        file[MAGIC.len()..MAGIC.len() + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(matches!(
            Opening::start(&file[..]),
            Err(LockError::NotABackup)
        ));
        // Even 1 GiB is too much for a small Pi: refused before any work.
        file[MAGIC.len()..MAGIC.len() + 4].copy_from_slice(&(1024u32 * 1024).to_be_bytes());
        assert!(matches!(
            Opening::start(&file[..]),
            Err(LockError::NotABackup)
        ));
    }

    #[test]
    fn a_file_may_ask_for_at_most_twice_what_bottleship_uses() {
        let key = quick_key("p");
        let mut file = lock(&key, b"x");
        let memory = MAGIC.len()..MAGIC.len() + 4;
        let passes = MAGIC.len() + 4..MAGIC.len() + 8;
        file[memory.clone()].copy_from_slice(&(128u32 * 1024).to_be_bytes());
        file[passes.clone()].copy_from_slice(&6u32.to_be_bytes());
        assert!(Opening::start(&file[..]).is_ok());
        // 256 MiB (the old limit) is now too much.
        file[memory.clone()].copy_from_slice(&(256u32 * 1024).to_be_bytes());
        assert!(matches!(
            Opening::start(&file[..]),
            Err(LockError::NotABackup)
        ));
        file[memory].copy_from_slice(&(64u32 * 1024).to_be_bytes());
        file[passes].copy_from_slice(&7u32.to_be_bytes());
        assert!(matches!(
            Opening::start(&file[..]),
            Err(LockError::NotABackup)
        ));
    }

    #[test]
    fn passphrases_follow_the_rules() {
        assert_eq!(
            check_new_passphrase("short"),
            Err(PassphraseRefused::TooShort)
        );
        assert_eq!(check_new_passphrase("twelve chars"), Ok(()));
        assert_eq!(
            check_new_passphrase(&"x".repeat(MAX_PASSPHRASE_BYTES + 1)),
            Err(PassphraseRefused::TooLong)
        );
    }
}
