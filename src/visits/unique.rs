//! Unique visitors: one estimate a day of how many different visitors came
//! (stage 5, task 7; job 7 part C).
//!
//! Each counted visit is turned into a **code**: an HMAC-SHA256, under the
//! day's random **key**, of the visitor's address (as the guessing limits see
//! it, so an IPv6 address is its /64) and the first 512 bytes of their
//! browser's `User-Agent`, or of a member's account number. The code is cut
//! to 16 bytes and fed to a HyperLogLog-style estimator, which keeps at most
//! 12 KB a day whatever the number of visitors (precision 14: about 0.8%
//! typical error, so "usually within 2%" holds). Then the code and the address
//! are dropped: no list of visitors is kept anywhere.
//!
//! The key lives only in memory, is wiped when it is replaced, and a new one
//! is made at midnight, so a code from one day can't be matched with the next
//! day's: nobody is followed from one day to the next, and days can't be
//! added up. Only the day's number reaches the database.
//!
//! A day is **partial** when part of it wasn't counted: the first day after
//! a start, and a day when the Visit counts switch changed.

use std::net::IpAddr;

use cardinality_estimator::CardinalityEstimator;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// The estimator's precision: 2^14 registers of 6 bits (12 KB at most).
/// The crate's default, 12, has about 1.6% typical error, so a day would miss
/// "within 2%" about one time in five; 14 has about 0.8%.
const PRECISION: usize = 14;

/// The codes are already keyed and random, so their first 8 bytes are used as
/// the estimator's hash directly ([`CardinalityEstimator::insert_hash`]); the
/// hasher named here is never called.
type Counter =
    CardinalityEstimator<[u8; 16], std::collections::hash_map::DefaultHasher, PRECISION, 6>;

/// The longest `User-Agent` mixed into a code.
const MAX_AGENT_BYTES: usize = 512;
/// Below this, the page says "fewer than 5" rather than a number.
pub const FEWEST_SHOWN: u64 = 5;

/// One day's number of different visitors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayCount {
    /// `2026-12-13`, in the site's time zone.
    pub day: String,
    pub visitors: u64,
    /// Part of the day wasn't counted (a restart, or the switch changed).
    pub partial: bool,
}

/// How a day's number is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    FewerThanFive,
    About(u64),
}

/// Very small numbers are shown as "fewer than 5".
pub fn shown(visitors: u64) -> Shown {
    if visitors < FEWEST_SHOWN {
        Shown::FewerThanFive
    } else {
        Shown::About(visitors)
    }
}

/// The day's estimator and its key.
pub struct Unique {
    /// Never written anywhere; wiped when dropped.
    key: Zeroizing<[u8; 32]>,
    counter: Counter,
    day: String,
    partial: bool,
}

impl std::fmt::Debug for Unique {
    /// The day and whether it is partial; never the key or the counter.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Unique")
            .field("day", &self.day)
            .field("partial", &self.partial)
            .finish_non_exhaustive()
    }
}

impl Unique {
    /// A new counter for `day` (empty until the first [`Self::roll`] names
    /// it), with a fresh key.
    pub fn new(day: String, partial: bool) -> Self {
        Self {
            key: fresh_key(&[0u8; 32]),
            counter: Counter::new(),
            day,
            partial,
        }
    }

    /// Counts a visitor who isn't signed in.
    pub fn add(&mut self, address: IpAddr, agent: &str) {
        let agent = agent.as_bytes();
        let code = self.code(&[
            b"stranger\0",
            crate::auth::counted_address(address).as_bytes(),
            b"\0",
            &agent[..agent.len().min(MAX_AGENT_BYTES)],
        ]);
        self.insert(code);
    }

    /// Counts a member who said Yes: the same member at two addresses is one
    /// visitor.
    pub fn add_member(&mut self, account: i64) {
        let code = self.code(&[b"account\0", &account.to_le_bytes()]);
        self.insert(code);
    }

    fn insert(&mut self, code: [u8; 16]) {
        let mut first = [0u8; 8];
        first.copy_from_slice(&code[..8]);
        self.counter.insert_hash(u64::from_le_bytes(first));
    }

    fn code(&self, parts: &[&[u8]]) -> [u8; 16] {
        let mut short = [0u8; 16];
        // A 32-byte key always fits HMAC; this can't fail.
        if let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(self.key.as_slice()) {
            for part in parts {
                mac.update(part);
            }
            let full = mac.finalize().into_bytes();
            short.copy_from_slice(&full[..16]);
        }
        short
    }

    /// The day's number so far.
    pub fn estimate(&self) -> u64 {
        u64::try_from(self.counter.estimate()).unwrap_or(u64::MAX)
    }

    /// The day being counted (empty before the first [`Self::roll`]).
    pub fn day(&self) -> &str {
        &self.day
    }

    /// Marks the day partial (the switch changed during it).
    pub fn mark_partial(&mut self) {
        self.partial = true;
    }

    /// When `today` differs from the counter's day: the closing day's number,
    /// and a new key and counter (not partial: the whole day is counted). The
    /// first call after a start only names the day.
    pub fn roll(&mut self, today: &str) -> Option<DayCount> {
        if today == self.day {
            return None;
        }
        if self.day.is_empty() {
            self.day = today.to_string();
            return None;
        }
        let closed = DayCount {
            day: std::mem::replace(&mut self.day, today.to_string()),
            visitors: self.estimate(),
            partial: self.partial,
        };
        self.key = fresh_key(&self.key);
        self.counter = Counter::new();
        self.partial = false;
        Some(closed)
    }

    /// The day so far, marked partial (a clean shutdown saves it).
    pub fn close_early(&self) -> DayCount {
        DayCount {
            day: self.day.clone(),
            visitors: self.estimate(),
            partial: true,
        }
    }

    /// A counter with a chosen key, so a test's estimate is the same each run.
    #[cfg(test)]
    pub(crate) fn with_key_for_test(day: &str, key: [u8; 32]) -> Self {
        Self {
            key: Zeroizing::new(key),
            counter: Counter::new(),
            day: day.to_string(),
            partial: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn key_for_test(&self) -> [u8; 32] {
        *self.key
    }

    #[cfg(test)]
    pub(crate) fn code_for_test(&self, address: IpAddr, agent: &str) -> [u8; 16] {
        let agent = agent.as_bytes();
        self.code(&[
            b"stranger\0",
            crate::auth::counted_address(address).as_bytes(),
            b"\0",
            &agent[..agent.len().min(MAX_AGENT_BYTES)],
        ])
    }
}

/// 32 random bytes. Without random numbers, a new key made from the old one,
/// so the day still changes key (it is never stored, so codes stay
/// unlinkable to anything written down).
fn fresh_key(old: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    let mut key = Zeroizing::new([0u8; 32]);
    if getrandom::fill(key.as_mut_slice()).is_err() {
        eprintln!(
            "Bottleship could not get random numbers for the unique visitor count; \
             it made the day's key from yesterday's instead."
        );
        let mut hash = Sha256::new();
        hash.update(b"bottleship-unique-key\0");
        hash.update(old);
        key.copy_from_slice(&hash.finalize());
    }
    key
}

#[cfg(test)]
#[path = "unique_tests.rs"]
mod tests;
