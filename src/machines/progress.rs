//! What the updates Bottleship asked for are doing (#686): the newest message
//! about each, in memory only. A message comes from another machine, so it is
//! taken only for an update asked for here, checked, and never stored or
//! logged.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ghostship_proto::progress::{Part, PartState, Step, UpdateProgress};

use super::live::UPDATE_ANSWER_SECONDS;

/// The most updates watched at once; more are run, only not shown.
const MAX_WATCHED: usize = 256;
/// Speed is worked out over at least this long.
const GAP: Duration = Duration::from_millis(400);
/// A part whose bytes haven't moved for this long has no speed to show: the
/// engine may have gone quiet, and the last one would be a claim of ours.
const STILL: Duration = Duration::from_secs(5);
/// No part is bigger than this; a larger number is cut to it.
const MOST_BYTES: u64 = 1 << 40;

/// An update as last heard of, with what follows from earlier messages.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub progress: UpdateProgress,
    /// Bytes a second, for the parts downloading.
    pub rates: HashMap<String, u64>,
    /// The last step before any putting back: the one that failed, if one did.
    pub reached: Step,
    pub put_back: bool,
}

/// Bytes a second for each part downloading in `now`, `apart` after `then`;
/// `before` is what was known.
fn speeds(
    then: &UpdateProgress,
    now: &UpdateProgress,
    before: &HashMap<String, u64>,
    apart: Duration,
) -> HashMap<String, u64> {
    let millis = u64::try_from(apart.as_millis()).unwrap_or(u64::MAX).max(1);
    let mut rates = HashMap::new();
    for part in &now.parts {
        if part.state != PartState::Downloading {
            continue;
        }
        let old = then
            .parts
            .iter()
            .find(|old| old.id == part.id && old.state == PartState::Downloading);
        let kept = before.get(&part.id).copied();
        let rate = match old {
            Some(old) if part.got > old.got => {
                let new = (part.got - old.got).saturating_mul(1000) / millis;
                Some(kept.map_or(new, |kept| (kept + new) / 2))
            }
            _ => kept,
        };
        if let Some(rate) = rate {
            rates.insert(part.id.clone(), rate);
        }
    }
    rates
}

struct Watched {
    /// Runs waiting for this update; it goes when the last one ends.
    holders: usize,
    since: Instant,
    /// When speed was last worked out, and the bytes then.
    measured: Option<(Instant, UpdateProgress)>,
    /// When each downloading part's bytes last grew.
    moved: HashMap<String, Instant>,
    seen: Option<Seen>,
}

/// The newest state, without the speed of a part that has stood still.
fn current(one: &Watched) -> Option<Seen> {
    let mut seen = one.seen.clone()?;
    seen.rates
        .retain(|id, _| one.moved.get(id).is_some_and(|at| at.elapsed() < STILL));
    Some(seen)
}

/// Whether this part is further than `before` had it (or new to us).
fn grew(part: &Part, before: Option<&Seen>) -> bool {
    before
        .and_then(|seen| seen.progress.parts.iter().find(|old| old.id == part.id))
        .is_none_or(|old| part.got > old.got)
}

/// Host, name, and whether it is a stack (a container may share the name).
type Key = (String, String, bool);
static WATCHED: std::sync::LazyLock<Mutex<HashMap<Key, Watched>>> =
    std::sync::LazyLock::new(Mutex::default);

fn watched() -> std::sync::MutexGuard<'static, HashMap<Key, Watched>> {
    WATCHED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn key(machine: &str, of: &str, stack: bool) -> Key {
    (machine.to_string(), of.to_string(), stack)
}

/// Progress for this update will be taken, until [`finish`].
pub fn expect(machine: &str, of: &str, stack: bool) {
    let mut watched = watched();
    let kept = Duration::from_secs(UPDATE_ANSWER_SECONDS);
    watched.retain(|_, one| one.since.elapsed() < kept);
    let room = watched.len() < MAX_WATCHED;
    match watched.entry(key(machine, of, stack)) {
        std::collections::hash_map::Entry::Occupied(mut one) => one.get_mut().holders += 1,
        std::collections::hash_map::Entry::Vacant(place) if room => {
            place.insert(Watched {
                holders: 1,
                since: Instant::now(),
                measured: None,
                moved: HashMap::new(),
                seen: None,
            });
        }
        std::collections::hash_map::Entry::Vacant(_) => {}
    }
}

/// A message from `machine`; dropped unless it was asked for and reads right.
pub fn take(machine: &str, mut progress: UpdateProgress) {
    if progress.problem().is_some() {
        return;
    }
    for part in &mut progress.parts {
        part.total = part.total.min(MOST_BYTES);
        part.got = part.got.min(MOST_BYTES);
    }
    let mut watched = watched();
    let Some(one) = watched.get_mut(&key(machine, &progress.of, progress.stack)) else {
        return;
    };
    let mut rates = one
        .seen
        .as_ref()
        .map(|seen| seen.rates.clone())
        .unwrap_or_default();
    match &one.measured {
        Some((at, then)) if at.elapsed() >= GAP => {
            rates = speeds(then, &progress, &rates, at.elapsed());
            one.measured = Some((Instant::now(), progress.clone()));
        }
        Some(_) => {}
        None => one.measured = Some((Instant::now(), progress.clone())),
    }
    one.moved
        .retain(|id, _| progress.parts.iter().any(|part| part.id == *id));
    for part in &progress.parts {
        if part.state == PartState::Downloading && grew(part, one.seen.as_ref()) {
            one.moved.insert(part.id.clone(), Instant::now());
        }
    }
    one.seen = Some(after(one.seen.take(), progress, rates));
}

/// What is seen once `progress` came.
fn after(before: Option<Seen>, progress: UpdateProgress, rates: HashMap<String, u64>) -> Seen {
    let mut reached = progress.step;
    let mut put_back = progress.step == Step::PuttingBack;
    if let Some(before) = before {
        put_back |= before.put_back;
        if put_back {
            reached = before.reached;
        }
    }
    if put_back && let Some(failed) = progress.failed {
        reached = failed;
    }
    Seen {
        progress,
        rates,
        reached,
        put_back,
    }
}

/// The newest of an update being watched.
pub fn seen(machine: &str, of: &str, stack: bool) -> Option<Seen> {
    watched().get(&key(machine, of, stack)).and_then(current)
}

/// The update ended for one run: the newest of it, to keep with that run.
pub fn finish(machine: &str, of: &str, stack: bool) -> Option<Seen> {
    let mut watched = watched();
    let at = key(machine, of, stack);
    let one = watched.get_mut(&at)?;
    one.holders = one.holders.saturating_sub(1);
    let last = current(one);
    if one.holders == 0 {
        watched.remove(&at);
    }
    last
}

#[cfg(test)]
#[path = "progress_tests.rs"]
mod tests;
