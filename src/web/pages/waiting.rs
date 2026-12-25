//! What an import read, waiting in memory (never on disk) between the list
//! and its Confirm: under a one-time ticket, for its admin only, for 30
//! minutes. Few and short-lived.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

pub(super) const SECONDS: i64 = 30 * 60;
const MOST: usize = 20;

struct Pending<T> {
    account: i64,
    made: i64,
    read: Arc<T>,
}

impl<T> Pending<T> {
    /// It is this admin's, and not too old.
    fn usable(&self, account: i64, at: i64) -> bool {
        self.account == account && at - self.made < SECONDS
    }
}

pub(super) struct Waiting<T>(LazyLock<Mutex<HashMap<String, Pending<T>>>>);

impl<T> Waiting<T> {
    pub(super) const fn new() -> Self {
        Self(LazyLock::new(|| Mutex::new(HashMap::new())))
    }

    /// Keeps `read`, and says its ticket. Past the most kept, the oldest goes.
    pub(super) fn keep(&self, account: i64, read: Arc<T>, at: i64) -> Option<String> {
        let ticket = crate::auth::random_bytes::<16>()
            .ok()
            .map(|bytes| crate::auth::hex(&bytes))?;
        let mut waiting = self.0.lock().ok()?;
        waiting.retain(|_, pending| at - pending.made < SECONDS);
        if waiting.len() >= MOST {
            let oldest = waiting
                .iter()
                .min_by_key(|(_, pending)| pending.made)
                .map(|(ticket, _)| ticket.clone())?;
            waiting.remove(&oldest);
        }
        let pending = Pending {
            account,
            made: at,
            read,
        };
        waiting.insert(ticket.clone(), pending);
        Some(ticket)
    }

    /// Looks at it without using it up.
    pub(super) fn peek(&self, ticket: &str, account: i64, at: i64) -> Option<Arc<T>> {
        let waiting = self.0.lock().ok()?;
        let pending = waiting.get(ticket)?;
        pending
            .usable(account, at)
            .then(|| Arc::clone(&pending.read))
    }

    /// Takes it, once. Anyone else's try leaves it where it is.
    pub(super) fn take(&self, ticket: &str, account: i64, at: i64) -> Option<Arc<T>> {
        let mut waiting = self.0.lock().ok()?;
        if !waiting.get(ticket)?.usable(account, at) {
            return None;
        }
        waiting.remove(ticket).map(|pending| pending.read)
    }
}
