//! One connection's stacks request and the answer being put together, as
//! the inventory does: asked with the inventory, only of a Ghostship whose
//! Hello lists `stacks` and whose machine allows `containers`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use ghostship_proto::ToGhostship;
use ghostship_proto::inventory::MAX_PAGES;
use ghostship_proto::stacks::{StacksAsk, StacksPage};

/// How long an answer may take.
const ANSWER_WITHIN: Duration = Duration::from_secs(60);
/// Asked at most this often.
const ASK_GAP: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
pub struct Session {
    asked: Option<(u64, Instant)>,
    last_asked: Option<Instant>,
    got: BTreeMap<u32, StacksPage>,
}

/// Ids of stacks requests, apart from every other request's (high, so they
/// never meet the hub's or the inventory's).
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 48);

/// A stacks request with a fresh id.
pub fn request(now: i64) -> ToGhostship {
    let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    ToGhostship::StacksAsk(StacksAsk { id, at: now })
}

impl Session {
    /// Whether to ask now; noted as the request being answered.
    pub fn admit(&mut self, request: &ToGhostship) -> bool {
        let ToGhostship::StacksAsk(asked) = request else {
            return true;
        };
        let in_flight = self
            .asked
            .is_some_and(|(_, at)| at.elapsed() < ANSWER_WITHIN);
        if in_flight || self.last_asked.is_some_and(|at| at.elapsed() < ASK_GAP) {
            return false;
        }
        self.asked = Some((asked.id, Instant::now()));
        self.last_asked = Some(Instant::now());
        self.got.clear();
        true
    }

    /// Takes one page; every page once the answer is whole. Pages for
    /// another id, late, out of range or disagreeing are dropped.
    pub fn take(&mut self, page: StacksPage) -> Option<Vec<StacksPage>> {
        let (id, at) = self.asked?;
        if page.id != id || at.elapsed() >= ANSWER_WITHIN {
            return None;
        }
        if page.pages == 0 || page.pages > MAX_PAGES || page.page >= page.pages {
            return None;
        }
        if self
            .got
            .values()
            .next()
            .is_some_and(|first| first.pages != page.pages)
        {
            self.asked = None;
            self.got.clear();
            return None;
        }
        let pages = page.pages;
        self.got.entry(page.page).or_insert(page);
        if self.got.len() < pages as usize {
            return None;
        }
        self.asked = None;
        Some(std::mem::take(&mut self.got).into_values().collect())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use ghostship_proto::stacks::Engine;

    fn page(id: u64, page: u32, pages: u32) -> StacksPage {
        StacksPage {
            id,
            at: 0,
            page,
            pages,
            truncated: false,
            engine: Engine::Podman,
            selinux: None,
            stacks: Vec::new(),
            bind_roots: Vec::new(),
        }
    }

    #[test]
    fn pages_come_together_once_asked() {
        let mut session = Session::default();
        assert!(session.take(page(1, 0, 1)).is_none(), "not asked");
        let asked = ToGhostship::StacksAsk(StacksAsk { id: 5, at: 0 });
        assert!(session.admit(&asked));
        assert!(!session.admit(&asked), "one at a time");
        assert!(session.take(page(6, 0, 2)).is_none(), "another id");
        assert!(session.take(page(5, 1, 2)).is_none());
        let whole = session.take(page(5, 0, 2)).unwrap();
        assert_eq!(
            whole.iter().map(|page| page.page).collect::<Vec<_>>(),
            [0, 1]
        );
    }
}
