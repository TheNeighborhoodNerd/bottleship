//! Sends what an update is doing to Bottleship (#686): the newest state, at
//! most once a second unless its step changed, and only into a session whose
//! Bottleship asked. A message that can't go now is tried again.

use std::time::Duration;

use ghostship_engine::progress::Tracker;
use ghostship_proto::progress::{GAP_MILLIS, UpdateProgress};
use tokio::sync::watch;
use tokio::time::Instant;

/// How often the state is looked at, and how often an unchanged one is said
/// again (a session may have closed on it).
const LOOK: Duration = Duration::from_millis(250);
const AGAIN: Duration = Duration::from_secs(10);

/// One update being told of: give [`Telling::tracker`] to the work, and call
/// [`Telling::end`] before its outcome is sent.
pub struct Telling {
    pub tracker: Tracker,
    task: tokio::task::JoinHandle<()>,
}

impl Telling {
    pub fn start(of: &str, stack: bool) -> Self {
        let (tracker, seen) = Tracker::new(of, stack);
        let task = tokio::spawn(forward(seen, |progress| {
            crate::away::send_progress(progress)
        }));
        Self { tracker, task }
    }

    /// Sends the last state, and nothing after it.
    pub async fn end(self) {
        drop(self.tracker);
        let _ = self.task.await;
    }
}

/// Whether `now` is to be sent, `last` having gone `since` ago.
fn due(last: Option<&UpdateProgress>, now: &UpdateProgress, since: Duration) -> bool {
    // Nothing is told before the work says which steps it takes: stopping a
    // stack is no update.
    if now.plan.is_empty() {
        return false;
    }
    match last {
        None => true,
        Some(last) if last.step != now.step => true,
        Some(last) if last != now => since >= Duration::from_millis(GAP_MILLIS),
        Some(_) => since >= AGAIN,
    }
}

async fn forward(
    seen: watch::Receiver<UpdateProgress>,
    mut send: impl FnMut(&UpdateProgress) -> bool,
) {
    let mut last: Option<(UpdateProgress, Instant)> = None;
    loop {
        // An error: the work let go of its tracker, so this state is its last.
        let ended = seen.has_changed().is_err();
        let now = seen.borrow().clone();
        let (sent, since) = match &last {
            Some((sent, at)) => (Some(sent), at.elapsed()),
            None => (None, Duration::ZERO),
        };
        let wanted = if ended {
            !now.plan.is_empty() && sent != Some(&now)
        } else {
            due(sent, &now, since)
        };
        if wanted && send(&now) {
            last = Some((now, Instant::now()));
        }
        if ended {
            return;
        }
        tokio::time::sleep(LOOK).await;
    }
}

#[cfg(test)]
#[path = "progress_tests.rs"]
mod tests;
