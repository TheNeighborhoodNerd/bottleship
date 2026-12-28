//! What a stop waits for: changes made in several steps with no note to put
//! them right afterwards (adding a container, a stack change, a disk, card or
//! account change, loading an image). Once told to stop, no new work is
//! taken, and these get a few seconds to end.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::sync::watch;

/// How long they get. With the second a file may take to be written, this
/// stays under the 10 seconds an engine waits before it kills.
pub const WAIT: Duration = Duration::from_secs(7);

/// After the last one ends, for its answer to be sent.
const SENDING: Duration = Duration::from_millis(300);

/// Said of a change on the machine that a stop couldn't wait for.
pub const CUT_SHORT: &str = "Ghostship stopped before this was finished: it may be done, part done or still going, so look before going on";

/// Said to whoever asks for work after the stop.
pub const STOPPING: &str = "Ghostship is stopping: try again in a moment";

pub struct Gate {
    closed: AtomicBool,
    running: watch::Sender<usize>,
    /// The time is up: what can still say so does.
    late: watch::Sender<bool>,
}

pub static GATE: LazyLock<Gate> = LazyLock::new(Gate::new);

/// Held by one piece of work while it runs.
pub struct Work<'a>(&'a Gate);

impl Drop for Work<'_> {
    fn drop(&mut self) {
        self.0
            .running
            .send_modify(|running| *running = running.saturating_sub(1));
    }
}

impl Gate {
    fn new() -> Self {
        Self {
            closed: AtomicBool::new(false),
            running: watch::Sender::new(0),
            late: watch::Sender::new(false),
        }
    }

    /// Counts one piece of work in, until what's returned is dropped.
    pub fn begin(&self) -> Work<'_> {
        self.running.send_modify(|running| *running += 1);
        Work(self)
    }

    /// Takes no new work from now on.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Ends once a stop has waited as long as it does.
    pub async fn late(&self) {
        let _ = self.late.subscribe().wait_for(|late| *late).await;
    }

    /// Waits for the work under way, at most `limit`, while `meanwhile`
    /// goes on (it is what sends the answers). Nothing under way: at once.
    pub async fn finish(&self, limit: Duration, meanwhile: impl Future<Output = ()>) {
        let mut running = self.running.subscribe();
        if *running.borrow() == 0 {
            return;
        }
        eprintln!("Finishing what is under way first.");
        let ended = async {
            let done = running.wait_for(|running| *running == 0);
            if tokio::time::timeout(limit, done).await.is_err() {
                self.late.send_replace(true);
            }
            tokio::time::sleep(SENDING).await;
        };
        tokio::select! {
            () = ended => {}
            () = meanwhile => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[tokio::test]
    async fn a_stop_waits_only_while_something_runs_and_not_for_ever() {
        let gate = Gate::new();
        let started = Instant::now();
        gate.finish(WAIT, std::future::pending()).await;
        assert!(started.elapsed() < SENDING);

        // It ends when the work does.
        let work = gate.begin();
        let short = Duration::from_millis(100);
        let started = Instant::now();
        tokio::join!(gate.finish(WAIT, std::future::pending()), async {
            tokio::time::sleep(short).await;
            drop(work);
        });
        assert!(started.elapsed() >= short + SENDING);
        assert!(started.elapsed() < WAIT);

        // Work that doesn't end is told it is late, and left.
        let _work = gate.begin();
        let started = Instant::now();
        let mut told = false;
        tokio::join!(gate.finish(short, std::future::pending()), async {
            gate.late().await;
            told = true;
        });
        assert!(told);
        assert!(started.elapsed() >= short + SENDING);
        assert!(started.elapsed() < WAIT);
    }

    #[test]
    fn no_new_work_once_closed() {
        let gate = Gate::new();
        assert!(!gate.closed());
        gate.close();
        assert!(gate.closed());
    }
}
