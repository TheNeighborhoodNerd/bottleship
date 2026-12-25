//! Edits between the editor and the write, in memory only: a random token,
//! the admin who made it, the machine, the stack, the files as they were and
//! as edited, and the marks the write expects. 15 minutes, at most 50 in
//! all; a token works only for the account that made it. A restart loses
//! them, and the review page says so.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use ghostship_proto::stacks::{StackFile, StackFileMark, StackPlace};

use super::store::Source;

/// How long a draft is kept.
pub const DRAFT_TIME: Duration = Duration::from_secs(15 * 60);
/// The most drafts kept; the oldest goes first.
pub const MAX_DRAFTS: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub account: i64,
    pub machine: String,
    pub place: StackPlace,
    /// The files as they were when the editor opened (empty for a new stack).
    pub before: Vec<StackFile>,
    /// The files as edited.
    pub files: Vec<StackFile>,
    pub remove: Vec<String>,
    pub expect: Vec<StackFileMark>,
    pub source: Source,
    /// The app template it was made from (`Source::Template`).
    pub template: Option<String>,
    /// Containers stopped before the write (a converted compose project's
    /// old containers, when the admin ticked it).
    pub stop_first: Vec<String>,
    /// A version from Git waiting for approval: writing this draft approves
    /// it (C4).
    pub git: Option<GitVersion>,
}

/// The version from Git a draft holds: its source, hash and powers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitVersion {
    pub source: i64,
    pub hash: Vec<u8>,
    pub powers: Vec<String>,
}

struct Kept {
    token: String,
    at: Instant,
    draft: Draft,
}

static DRAFTS: Mutex<Vec<Kept>> = Mutex::new(Vec::new());

fn drafts() -> std::sync::MutexGuard<'static, Vec<Kept>> {
    DRAFTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Keeps a draft; its token, or `None` when no random token could be made.
pub fn keep(draft: Draft) -> Option<String> {
    keep_at(draft, Instant::now())
}

pub fn keep_at(draft: Draft, now: Instant) -> Option<String> {
    let token = crate::auth::new_token().ok()?;
    let mut kept = drafts();
    kept.retain(|kept| now.saturating_duration_since(kept.at) < DRAFT_TIME);
    while kept.len() >= MAX_DRAFTS {
        kept.remove(0);
    }
    kept.push(Kept {
        token: token.clone(),
        at: now,
        draft,
    });
    Some(token)
}

fn find(token: &str, account: i64, now: Instant, take: bool) -> Option<Draft> {
    if token.is_empty() {
        return None;
    }
    let mut kept = drafts();
    let index = kept.iter().position(|kept| {
        kept.token == token
            && kept.draft.account == account
            && now.saturating_duration_since(kept.at) < DRAFT_TIME
    })?;
    if take {
        Some(kept.remove(index).draft)
    } else {
        kept.get(index).map(|kept| kept.draft.clone())
    }
}

/// The draft, once, only for the account that made it, within its time.
pub fn take(token: &str, account: i64) -> Option<Draft> {
    find(token, account, Instant::now(), true)
}

pub fn take_at(token: &str, account: i64, now: Instant) -> Option<Draft> {
    find(token, account, now, true)
}

/// The draft, left in place (the review page shows it before the write).
pub fn peek(token: &str, account: i64) -> Option<Draft> {
    find(token, account, Instant::now(), false)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use ghostship_proto::stacks::{FolderRole, StackKind};

    fn draft(account: i64) -> Draft {
        Draft {
            template: None,
            account,
            machine: "machine-0001".into(),
            place: StackPlace {
                kind: StackKind::Quadlet,
                role: FolderRole::Stacks,
                folder: 0,
                name: "media".into(),
            },
            before: Vec::new(),
            files: Vec::new(),
            remove: Vec::new(),
            expect: Vec::new(),
            source: Source::Hand,
            stop_first: Vec::new(),
            git: None,
        }
    }

    #[test]
    fn drafts_expire_and_belong_to_one_admin() {
        let now = Instant::now();
        let token = keep_at(draft(9_001), now).unwrap();
        assert!(find(&token, 9_002, now, false).is_none(), "another account");
        assert!(take_at(&token, 9_001, now + DRAFT_TIME + Duration::from_secs(1)).is_none());
        let token = keep_at(draft(9_001), now).unwrap();
        assert_eq!(peek(&token, 9_001).map(|draft| draft.account), Some(9_001));
        assert!(take(&token, 9_001).is_some());
        assert!(take(&token, 9_001).is_none(), "once");
    }

    #[test]
    fn the_oldest_draft_goes_first() {
        let now = Instant::now();
        let first = keep_at(draft(9_101), now).unwrap();
        for _ in 0..MAX_DRAFTS {
            keep_at(draft(9_102), now).unwrap();
        }
        assert!(take_at(&first, 9_101, now).is_none());
    }
}
