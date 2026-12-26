//! Warnings kept while Bottleship is away (step 44e, `f118`). Ghostship
//! watches its machine with the same rules Bottleship uses
//! (`ghostship_proto::conditions`). While it can't reach Bottleship (no
//! session, or nothing heard for [`QUIET_SECONDS`]), each change goes in a
//! small log in `/data`: what, the value at its worst, first and last seen,
//! how many times, still so or not. Updates that finish with no session to
//! tell go there too. On the first connection back the log is taken (kept
//! aside until Bottleship says it has it) and sent as one summary of facts;
//! Bottleship writes the words.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;

use ghostship_proto::conditions::{self, Level};
use ghostship_proto::{
    AwayItem, AwayKind, AwaySummary, AwayUpdate, FromGhostship, HostChange, MAX_AWAY_ITEMS,
    MAX_AWAY_UPDATES, SecurityKind, UpdateOutcome,
};
use serde::{Deserialize, Serialize};

/// Whether a session with Bottleship is open now, and when Bottleship was
/// last heard.
static CONNECTED: AtomicBool = AtomicBool::new(false);
static LAST_HEARD: AtomicI64 = AtomicI64::new(0);
/// The open session's way to send to Bottleship (update outcomes use it
/// whichever session started them).
static SESSION: std::sync::Mutex<Option<tokio::sync::mpsc::Sender<FromGhostship>>> =
    std::sync::Mutex::new(None);
/// The open session's sender, once its Bottleship asked for update progress
/// (#686): the sender itself is kept, so progress can never go into a session
/// that didn't ask.
static PROGRESS_SESSION: std::sync::Mutex<Option<tokio::sync::mpsc::Sender<FromGhostship>>> =
    std::sync::Mutex::new(None);
/// This session's Bottleship said it knows Suricata's messages (step 50,
/// `ToGhostship::SecurityWanted`). Forgotten with the session: an older
/// Bottleship never gets them.
static SECURITY_WANTED: AtomicBool = AtomicBool::new(false);
/// This session's Bottleship asked for host watch (#73), so it knows host
/// watch's away lines. Forgotten with the session.
static HOST_WATCH_WANTED: AtomicBool = AtomicBool::new(false);
/// Update results given to a session Bottleship hasn't been heard on since: a
/// link can be dead a while before the session notices, and what went into it
/// is lost.
static UNHEARD: std::sync::Mutex<Unheard> = std::sync::Mutex::new(Unheard(Vec::new()));
/// Anything heard this long after a result was sent shows the link outlived it.
const HEARD_AFTER: i64 = 2;
/// One change to the log files at a time.
static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// How often the machine is looked at.
const WATCH_SECONDS: u64 = 30;
/// Nothing heard from Bottleship this long counts as away (the link may be
/// dead before the session notices).
pub const QUIET_SECONDS: i64 = 2 * 45 + 10;
/// How long something must stay fine before it counts as cleared (as
/// Bottleship's `CLEAR_SECONDS`).
const CLEAR_SECONDS: i64 = 5 * 60;
/// The most bytes of a log file read.
const MAX_FILE: u64 = 1024 * 1024;
/// Names and words are cut to these.
const MAX_SUBJECT: usize = 128;
const MAX_MESSAGE: usize = 300;

/// Something was kept for the summary that shouldn't wait for its timer.
static NEWS: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// The open session sends its summary now.
pub fn tell_soon() {
    NEWS.notify_one();
}

/// Ends when [`tell_soon`] was called.
pub async fn news() {
    NEWS.notified().await;
}

/// The session opened (with its sender) or ended.
pub fn set_session(sender: Option<tokio::sync::mpsc::Sender<FromGhostship>>) {
    SECURITY_WANTED.store(false, Ordering::SeqCst);
    HOST_WATCH_WANTED.store(false, Ordering::SeqCst);
    *PROGRESS_SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    CONNECTED.store(sender.is_some(), Ordering::SeqCst);
    // A call to send kept from while there was no session: the new one sends
    // once it has heard what Bottleship reads.
    if sender.is_some() {
        let _ = futures_util::FutureExt::now_or_never(NEWS.notified());
    }
    *SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = sender;
}

/// This session's Bottleship knows Suricata's messages.
pub fn want_security() {
    SECURITY_WANTED.store(true, Ordering::SeqCst);
}

/// Whether this session's Bottleship knows Suricata's messages.
pub fn security_wanted() -> bool {
    SECURITY_WANTED.load(Ordering::SeqCst)
}

/// This session's Bottleship knows host watch's away lines (#73).
pub fn want_host_watch() {
    HOST_WATCH_WANTED.store(true, Ordering::SeqCst);
}

/// Whether this session's Bottleship knows host watch's away lines.
pub fn host_watch_wanted() -> bool {
    HOST_WATCH_WANTED.load(Ordering::SeqCst)
}

/// This session's Bottleship shows update progress (#686).
pub fn want_progress(sender: tokio::sync::mpsc::Sender<FromGhostship>) {
    *PROGRESS_SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(sender);
}

/// Sends an update's progress if the open session asked for it and has room
/// now; it never waits.
pub fn send_progress(progress: &ghostship_proto::progress::UpdateProgress) -> bool {
    PROGRESS_SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .is_some_and(|sender| {
            sender
                .try_send(FromGhostship::UpdateProgress(progress.clone()))
                .is_ok()
        })
}

fn is_host_watch(entry: &Entry) -> bool {
    matches!(entry.kind, AwayKind::HostWatch { .. })
}

fn is_suricata(entry: &Entry) -> bool {
    matches!(
        entry.kind,
        AwayKind::Intrusion { .. } | AwayKind::SuricataStopped
    )
}

/// Bottleship was heard just now.
pub fn heard(data: &Path, now: i64) {
    LAST_HEARD.store(now, Ordering::SeqCst);
    let arrived = unheard().heard(now);
    // Results that outlived the link need no note on disk any more.
    for request in arrived {
        finished_running(data, request);
    }
}

/// Results sent, each with when.
struct Unheard(Vec<(i64, UpdateEntry)>);

impl Unheard {
    fn sent(&mut self, entry: UpdateEntry, now: i64) {
        if self.0.len() >= MAX_AWAY_UPDATES {
            self.0.remove(0);
        }
        self.0.push((now, entry));
    }

    /// It never went into the session after all. `false`: the session's end
    /// took it first, and has kept it.
    fn unsent(&mut self, entry: &UpdateEntry, at: i64) -> bool {
        let found = self
            .0
            .iter()
            .position(|(sent, one)| *sent == at && one == entry);
        if let Some(found) = found {
            self.0.remove(found);
        }
        found.is_some()
    }

    /// Lets go of what arrived: the request ids.
    fn heard(&mut self, now: i64) -> Vec<u64> {
        let mut arrived = Vec::new();
        self.0.retain(|(sent, result)| {
            let waiting = now < sent + HEARD_AFTER;
            if !waiting {
                arrived.extend(result.request);
            }
            waiting
        });
        arrived
    }

    fn take(&mut self) -> Vec<(i64, UpdateEntry)> {
        std::mem::take(&mut self.0)
    }
}

fn unheard() -> std::sync::MutexGuard<'static, Unheard> {
    UNHEARD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Tells Bottleship how an update ended: through whichever session is open
/// now; with none, kept for when Bottleship is back. `request`: the id of
/// the request it ends.
pub async fn tell_update(
    data: &Path,
    request: Option<u64>,
    container: &str,
    outcome: UpdateOutcome,
    message: String,
    keeps_mark: bool,
) {
    let entry = UpdateEntry {
        container: container.to_string(),
        outcome,
        message: message.clone(),
        request,
    };
    // Noted first: until Bottleship has it, a restart says it again.
    if let Some(request) = request {
        running_done(data, request, outcome, &entry.message);
    }
    // Listed before it is sent: the session can end right after taking it.
    let at = crate::link::now();
    unheard().sent(entry.clone(), at);
    let told = send_now(FromGhostship::Updated {
        container: container.to_string(),
        outcome,
        message,
        keeps_mark,
        request,
    })
    .await;
    if !told && unheard().unsent(&entry, at) && keep_update(data, entry, crate::link::now()) {
        // Kept for the summary.
        if let Some(request) = request {
            finished_running(data, request);
        }
    }
}

/// The session is over: results Bottleship wasn't heard after are kept, to go
/// again with the summary.
pub fn keep_unheard(data: &Path) {
    let results = unheard().take();
    for (sent, result) in results {
        let request = result.request;
        if keep_update(data, result, sent)
            && let Some(request) = request
        {
            finished_running(data, request);
        }
    }
}

/// An update this Ghostship is in the middle of: kept on disk, so one that a
/// restart cuts short is still told of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Running {
    /// Which start of Ghostship noted it.
    run: u64,
    request: u64,
    container: String,
    /// It had begun to change its container.
    #[serde(default)]
    changing: bool,
    /// How it ended, once that is known.
    #[serde(default)]
    done: Option<(UpdateOutcome, String)>,
}

/// Tells this start of Ghostship apart from the ones before.
static RUN: std::sync::LazyLock<u64> =
    std::sync::LazyLock::new(|| u64::from_le_bytes(rand_bytes()));

fn running_path(data: &Path) -> PathBuf {
    data.join("updates-running.json")
}

/// `false`: it couldn't be written.
fn keep_running(data: &Path, running: &[Running]) -> bool {
    if running.is_empty() {
        let _ = std::fs::remove_file(running_path(data));
        true
    } else {
        write(&running_path(data), &running)
    }
}

/// Notes that the update of `request` has begun.
pub fn note_running(data: &Path, request: u64, container: &str) {
    let _one = lock();
    let mut running: Vec<Running> = read(&running_path(data)).unwrap_or_default();
    if running.len() >= MAX_AWAY_UPDATES {
        running.remove(0);
    }
    running.push(Running {
        run: *RUN,
        request,
        container: container.chars().take(MAX_SUBJECT).collect(),
        changing: false,
        done: None,
    });
    keep_running(data, &running);
}

/// For [`ghostship_engine::update::CHANGING`]: notes that the update of
/// `request` is about to change its container.
pub fn changing_of(data: &Path, request: u64) -> ghostship_engine::update::Changing {
    let data = data.to_path_buf();
    std::sync::Arc::new(move || {
        // One still downloading when the stop came doesn't begin to change.
        if crate::winding_down::GATE.closed() {
            return Err("Ghostship is stopping, so nothing was changed".to_string());
        }
        note_changing(&data, request)
    })
}

fn note_changing(data: &Path, request: u64) -> Result<(), String> {
    let _one = lock();
    let mut running: Vec<Running> = read(&running_path(data)).unwrap_or_default();
    for one in &mut running {
        if one.run == *RUN && one.request == request {
            one.changing = true;
        }
    }
    if keep_running(data, &running) {
        Ok(())
    } else {
        Err("the update couldn't be noted down, so nothing was changed".to_string())
    }
}

/// Notes how the update of `request` ended.
fn running_done(data: &Path, request: u64, outcome: UpdateOutcome, message: &str) {
    let _one = lock();
    let Some(mut running) = read::<Vec<Running>>(&running_path(data)) else {
        return;
    };
    for one in &mut running {
        if one.run == *RUN && one.request == request {
            one.done = Some((outcome, message.chars().take(MAX_MESSAGE).collect()));
        }
    }
    keep_running(data, &running);
}

fn finished_running(data: &Path, request: u64) {
    let _one = lock();
    let Some(mut running) = read::<Vec<Running>>(&running_path(data)) else {
        return;
    };
    running.retain(|one| !(one.run == *RUN && one.request == request));
    keep_running(data, &running);
}

/// Keeps what came of updates that an earlier start of Ghostship left
/// unfinished, for the next summary. `ended`: the one that the engine's
/// journal settled. `left`: the one still to be put back, told of later.
pub fn end_cut_short(
    data: &Path,
    ended: Option<(String, UpdateOutcome, String)>,
    left: Option<&str>,
    now: i64,
) {
    let mut cut_short: Vec<Running> = {
        let _one = lock();
        let mut running: Vec<Running> = read(&running_path(data)).unwrap_or_default();
        running.retain(|one| {
            one.run != *RUN && (one.done.is_some() || Some(one.container.as_str()) != left)
        });
        running
    };
    // The journal is of one that had begun to change its container.
    cut_short.sort_by_key(|one| !one.changing);
    let mut ended = ended;
    for one in cut_short {
        let (outcome, message) = if let Some(done) = one.done {
            done
        } else if let Some((_, outcome, message)) =
            ended.take_if(|(name, ..)| *name == one.container)
        {
            (outcome, message)
        } else if one.changing {
            (
                UpdateOutcome::Broken,
                format!(
                    "Ghostship stopped while it was changing {}, so how that ended isn't known: check it by hand",
                    one.container
                ),
            )
        } else {
            (
                UpdateOutcome::NotUpdated,
                format!(
                    "Ghostship stopped before {} was changed: update it again",
                    one.container
                ),
            )
        };
        let entry = UpdateEntry {
            container: one.container,
            outcome,
            message,
            request: Some(one.request),
        };
        // The note goes only once the result is safely kept.
        if keep_update(data, entry, now) {
            let _one = lock();
            let mut running: Vec<Running> = read(&running_path(data)).unwrap_or_default();
            running.retain(|kept| !(kept.run == one.run && kept.request == one.request));
            keep_running(data, &running);
        }
    }
    // Begun by a Ghostship that noted nothing.
    if let Some((container, outcome, message)) = ended {
        note_update(data, &container, outcome, &message, now);
    }
}

/// Whether a session is open, and when Bottleship was last heard (0: not
/// since this started). For the health check's heartbeat.
pub fn link_state() -> (bool, i64) {
    (
        CONNECTED.load(Ordering::SeqCst),
        LAST_HEARD.load(Ordering::SeqCst),
    )
}

/// A session is open and Bottleship was heard lately.
pub fn reached(now: i64) -> bool {
    !away_now(now)
}

pub(crate) fn away_now(now: i64) -> bool {
    !CONNECTED.load(Ordering::SeqCst) || now - LAST_HEARD.load(Ordering::SeqCst) > QUIET_SECONDS
}

/// Sends through the open session, if there is one.
pub async fn send_now(message: FromGhostship) -> bool {
    let sender = SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    match sender {
        Some(sender) => sender.send(message).await.is_ok(),
        None => false,
    }
}

/// One thing in the log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub subject: String,
    pub kind: AwayKind,
    pub worst: Level,
    pub first_seen: i64,
    pub last_seen: i64,
    pub times: u32,
    pub still: bool,
}

/// An update kept for Bottleship.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpdateEntry {
    pub container: String,
    pub outcome: UpdateOutcome,
    pub message: String,
    /// The id of the request it ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<u64>,
}

/// The log: since when, the things, the updates.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Log {
    pub since: i64,
    pub entries: Vec<Entry>,
    pub updates: Vec<UpdateEntry>,
}

/// A log taken for sending, kept until Bottleship says it has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Sending {
    id: u64,
    log: Log,
}

fn log_path(data: &Path) -> PathBuf {
    data.join("while-away.json")
}

fn sending_path(data: &Path) -> PathBuf {
    data.join("while-away-sending.json")
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOG_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn read<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_FILE)
        .read_to_end(&mut bytes)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Writes a file so a power cut leaves the old one or the new one, whole.
fn write<T: Serialize>(path: &Path, value: &T) -> bool {
    let written = serde_json::to_vec(value)
        .map_err(std::io::Error::other)
        .and_then(|bytes| crate::config::write_private(path, &bytes));
    match written {
        Ok(()) => true,
        Err(error) => {
            eprintln!("What happened while Bottleship was away couldn't be kept: {error}");
            false
        }
    }
}

/// Forgets everything kept (unpaired, or paired again with another
/// Bottleship).
pub fn forget(data: &Path) {
    let _one = lock();
    let _ = std::fs::remove_file(log_path(data));
    let _ = std::fs::remove_file(sending_path(data));
    let _ = std::fs::remove_file(running_path(data));
}

/// Notes an update's outcome that couldn't be sent (no session).
pub fn note_update(data: &Path, container: &str, outcome: UpdateOutcome, message: &str, now: i64) {
    let entry = UpdateEntry {
        container: container.to_string(),
        outcome,
        message: message.to_string(),
        request: None,
    };
    keep_update(data, entry, now);
}

/// `false`: it couldn't be written.
fn keep_update(data: &Path, entry: UpdateEntry, now: i64) -> bool {
    let _one = lock();
    let mut log: Log = read(&log_path(data)).unwrap_or(Log {
        since: now,
        ..Log::default()
    });
    if log.updates.len() >= MAX_AWAY_UPDATES {
        log.updates.remove(0);
    }
    log.updates.push(UpdateEntry {
        container: entry.container.chars().take(MAX_SUBJECT).collect(),
        message: entry.message.chars().take(MAX_MESSAGE).collect(),
        ..entry
    });
    write(&log_path(data), &log)
}

/// Takes the log for sending: merged into anything sent before and not yet
/// confirmed, kept aside until Bottleship says it has it. Only what is
/// still allowed goes. `None`: nothing to send.
///
/// `security`: this Bottleship said it knows Suricata's lines (step 50);
/// `host_watch`: it asked for host watch (#73). Until one does, those lines
/// stay in the log (taken out of a summary waiting to go, too), so an older
/// Bottleship never gets a kind it can't read.
pub fn take_for_sending(
    data: &Path,
    allowed: &[String],
    security: bool,
    host_watch: bool,
    now: i64,
) -> Option<AwaySummary> {
    let held_back =
        |entry: &Entry| (!security && is_suricata(entry)) || (!host_watch && is_host_watch(entry));
    let _one = lock();
    let mut sending: Option<Sending> = read(&sending_path(data));
    let mut log: Option<Log> = read(&log_path(data));
    let mut held = Log {
        since: log.as_ref().map_or(now, |log| log.since),
        ..Log::default()
    };
    let mut changed = log.is_some();
    if !security || !host_watch {
        if let Some(sending) = &mut sending {
            let before = sending.log.entries.len();
            held.entries
                .extend(sending.log.entries.extract_if(.., |entry| held_back(entry)));
            if sending.log.entries.len() != before {
                // Not the same summary any more.
                held.since = held.since.min(sending.log.since);
                sending.id = u64::from_le_bytes(rand_bytes());
                changed = true;
            }
        }
        if let Some(log) = &mut log {
            let taken: Vec<Entry> = log
                .entries
                .extract_if(.., |entry| held_back(entry))
                .collect();
            for entry in taken {
                merge(&mut held.entries, entry);
            }
        }
    }
    if let Some(log) = log.filter(|log| !log.entries.is_empty() || !log.updates.is_empty()) {
        match &mut sending {
            Some(sending) => {
                // Already sent once: Bottleship may have stored it under its
                // id (its answer lost), so with more in it, it gets a new id
                // (it may repeat a line; it never loses one).
                sending.id = u64::from_le_bytes(rand_bytes());
                sending.log.since = sending.log.since.min(log.since);
                for entry in log.entries {
                    merge(&mut sending.log.entries, entry);
                }
                sending.log.updates.extend(log.updates);
                let extra = sending.log.updates.len().saturating_sub(MAX_AWAY_UPDATES);
                sending.log.updates.drain(..extra);
            }
            None => {
                let id = u64::from_le_bytes(rand_bytes());
                sending = Some(Sending { id, log });
            }
        }
    }
    // Nothing left in it: nothing to send.
    if sending
        .as_ref()
        .is_some_and(|sending| sending.log.entries.is_empty() && sending.log.updates.is_empty())
    {
        sending = None;
    }
    if changed {
        // The log changes only once the summary is safely written.
        let saved = match &sending {
            Some(sending) => write(&sending_path(data), sending),
            None => match std::fs::remove_file(sending_path(data)) {
                Err(error) => error.kind() == std::io::ErrorKind::NotFound,
                Ok(()) => true,
            },
        };
        if saved {
            if held.entries.is_empty() {
                let _ = std::fs::remove_file(log_path(data));
            } else {
                write(&log_path(data), &held);
            }
        }
    }
    let sending = sending?;
    let allows = |word: &str| allowed.iter().any(|allowed| allowed == word);
    let items: Vec<AwayItem> = sending
        .log
        .entries
        .iter()
        .filter(|entry| match entry.kind {
            AwayKind::Disk { .. } => allows("disks"),
            AwayKind::Temperature { .. } => allows("temperatures"),
            AwayKind::Container { .. } => allows("containers"),
            AwayKind::Intrusion { .. } | AwayKind::SuricataStopped => allows("suricata"),
            AwayKind::HostWatch { .. } => allows("hostwatch"),
        })
        .take(MAX_AWAY_ITEMS)
        .map(|entry| AwayItem {
            subject: entry.subject.clone(),
            kind: entry.kind,
            worst: entry.worst,
            first_ago: (now - entry.first_seen).max(0),
            last_ago: (now - entry.last_seen).max(0),
            times: entry.times,
            still: entry.still,
        })
        .collect();
    Some(AwaySummary {
        id: sending.id,
        seconds: (now - sending.log.since).max(0),
        items,
        updates: sending
            .log
            .updates
            .iter()
            .map(|update| AwayUpdate {
                container: update.container.clone(),
                outcome: update.outcome,
                message: update.message.clone(),
                request: update.request,
            })
            .collect(),
    })
}

/// The summary to send now, if any, cut to fit one message: cleared things
/// first, then the oldest updates, then the rest; dropped (with a line in
/// the log) if nothing fits. Measured, never sealed (sealing moves the
/// channel's counter on).
pub fn summary_to_send(
    data: &Path,
    allowed: &[String],
    ids: bool,
    now: i64,
) -> Option<FromGhostship> {
    let mut summary = take_for_sending(data, allowed, security_wanted(), host_watch_wanted(), now)?;
    // Only for a Bottleship that said it reads them.
    if !ids {
        for update in &mut summary.updates {
            update.request = None;
        }
    }
    loop {
        let message = FromGhostship::Away(summary.clone());
        let fits = serde_json::to_vec(&message)
            .is_ok_and(|plain| plain.len() <= ghostship_proto::MAX_MESSAGE);
        if fits {
            return Some(message);
        }
        if let Some(at) = summary.items.iter().position(|item| !item.still) {
            summary.items.remove(at);
        } else if !summary.updates.is_empty() {
            summary.updates.remove(0);
        } else if summary.items.pop().is_none() {
            drop_unsendable(data);
            return None;
        }
    }
}

/// Bottleship has summary `id`: it goes.
pub fn kept(data: &Path, id: u64) {
    let _one = lock();
    if read::<Sending>(&sending_path(data)).is_some_and(|sending| sending.id == id) {
        let _ = std::fs::remove_file(sending_path(data));
    }
}

/// A summary too big to send even cut down: dropped, with a line in the
/// log.
pub fn drop_unsendable(data: &Path) {
    let _one = lock();
    let _ = std::fs::remove_file(sending_path(data));
    eprintln!("What happened while Bottleship was away was too big to send, so it was dropped.");
}

fn rand_bytes() -> [u8; 8] {
    let mut bytes = [0u8; 8];
    // Only to tell summaries apart; the clock is enough if randomness fails.
    if getrandom(&mut bytes).is_err() {
        bytes = crate::link::now().to_le_bytes();
    }
    bytes
}

fn getrandom(bytes: &mut [u8]) -> std::io::Result<()> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")?.read_exact(bytes)
}

/// Adds an entry to a list, merged with one about the same thing.
fn merge(entries: &mut Vec<Entry>, entry: Entry) {
    if let Some(same) = entries
        .iter_mut()
        .find(|same| same.subject == entry.subject && kind_word(same.kind) == kind_word(entry.kind))
    {
        same.times = same.times.saturating_add(entry.times);
        if entry.worst >= same.worst {
            same.worst = entry.worst;
            same.kind = entry.kind;
        }
        same.first_seen = same.first_seen.min(entry.first_seen);
        same.last_seen = same.last_seen.max(entry.last_seen);
        same.still = entry.still;
        return;
    }
    if entries.len() < MAX_AWAY_ITEMS {
        entries.push(entry);
    }
}

fn kind_word(kind: AwayKind) -> &'static str {
    match kind {
        AwayKind::Disk { .. } => "disk",
        AwayKind::Temperature { .. } => "temperature",
        AwayKind::Container { .. } => "container",
        AwayKind::Intrusion { .. } => "intrusion",
        AwayKind::SuricataStopped => "suricata",
        AwayKind::HostWatch { .. } => "hostwatch",
    }
}

/// Notes what host watch saw while away (#73): each a line of its own, by
/// its subject. Only while away; nothing is ever cleared here (Bottleship's
/// own host watch judges again once it is back).
pub fn note_host_watch(data: &Path, seen: &[(HostChange, String, Level)], now: i64) {
    if seen.is_empty() || !away_now(now) {
        return;
    }
    let _one = lock();
    let path = log_path(data);
    let mut log: Log = read(&path).unwrap_or(Log {
        since: match LAST_HEARD.load(Ordering::SeqCst) {
            0 => now,
            heard => heard.min(now),
        },
        ..Log::default()
    });
    let changes: Vec<Change> = seen
        .iter()
        .take(MAX_HOST_WATCH_LINES)
        .map(|(what, subject, level)| Change::Raised {
            subject: subject.chars().take(MAX_SUBJECT).collect(),
            kind: AwayKind::HostWatch { what: *what },
            level: *level,
        })
        .collect();
    record(&mut log, &changes, now);
    write(&path, &log);
}

/// The most host watch lines noted in one look.
const MAX_HOST_WATCH_LINES: usize = 20;

/// Suricata alerts of one rule while away (step 50).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Intrusion {
    pub kind: SecurityKind,
    /// The rule's name.
    pub subject: String,
    pub signature_id: u64,
    /// 1 is the most serious (0: none given).
    pub severity: u8,
    pub times: u32,
}

/// The subject of "Suricata stopped".
const SURICATA: &str = "Suricata";
/// The most Suricata rules with a line of their own in the log; past that,
/// one [`OTHER_RULES`] count.
const MAX_INTRUSION_LINES: usize = 20;
pub const OTHER_RULES: &str = "Other rules";

/// Notes Suricata's alerts, and whether it is stopped, in the log of time
/// away (step 50): only while away, or to mark "stopped" over in a log
/// already kept. Alerts of one rule are one line, counted.
pub fn note_suricata(data: &Path, intrusions: &[Intrusion], stopped: bool, now: i64) {
    let _one = lock();
    let path = log_path(data);
    let existing: Option<Log> = read(&path);
    let away = away_now(now);
    let was_stopped = existing.as_ref().is_some_and(|log| {
        log.entries
            .iter()
            .any(|entry| entry.kind == AwayKind::SuricataStopped && entry.still)
    });
    if intrusions.is_empty() && stopped == was_stopped {
        return;
    }
    if !away && existing.is_none() {
        return;
    }
    let mut log = existing.unwrap_or(Log {
        since: match LAST_HEARD.load(Ordering::SeqCst) {
            0 => now,
            heard => heard.min(now),
        },
        ..Log::default()
    });
    record_suricata(&mut log, intrusions, stopped, away, now);
    write(&path, &log);
}

/// Adds Suricata's part to a log (only "stopped" being over, if not away).
fn record_suricata(log: &mut Log, intrusions: &[Intrusion], stopped: bool, away: bool, now: i64) {
    let mut changes = Vec::new();
    if stopped && away {
        changes.push(Change::Raised {
            subject: SURICATA.to_string(),
            kind: AwayKind::SuricataStopped,
            level: Level::Warning,
        });
    } else if !stopped {
        changes.push(Change::Cleared {
            word: "suricata",
            subject: SURICATA.to_string(),
        });
    }
    record(log, &changes, now);
    if !away {
        return;
    }
    for intrusion in intrusions {
        let level = if intrusion.severity == 1 {
            Level::Critical
        } else {
            Level::Warning
        };
        let same_rule = |entry: &Entry, subject: &str, kind: SecurityKind, id: u64| {
            matches!(entry.kind, AwayKind::Intrusion { kind: k, signature_id, .. } if k == kind && signature_id == id)
                && entry.subject == subject
        };
        let mut subject: String = intrusion.subject.chars().take(MAX_SUBJECT).collect();
        let (mut kind, mut signature_id) = (intrusion.kind, intrusion.signature_id);
        let known = log
            .entries
            .iter()
            .any(|entry| same_rule(entry, &subject, kind, signature_id));
        let rules = log
            .entries
            .iter()
            .filter(|entry| matches!(entry.kind, AwayKind::Intrusion { .. }))
            .count();
        // Past [`MAX_INTRUSION_LINES`] rules, the rest are one count.
        if !known && rules >= MAX_INTRUSION_LINES {
            subject = OTHER_RULES.to_string();
            kind = SecurityKind::Alert;
            signature_id = 0;
        }
        let away_kind = AwayKind::Intrusion {
            kind,
            signature_id,
            severity: intrusion.severity,
        };
        if let Some(entry) = log
            .entries
            .iter_mut()
            .find(|entry| same_rule(entry, &subject, kind, signature_id))
        {
            entry.times = entry.times.saturating_add(intrusion.times);
            if level >= entry.worst {
                entry.worst = level;
                entry.kind = away_kind;
            }
            entry.last_seen = now;
            continue;
        }
        if log.entries.len() >= MAX_AWAY_ITEMS {
            // Room is made by the least serious thing that is over, and
            // never by something more serious than this one.
            let Some(least) = log
                .entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| !entry.still && entry.worst <= level)
                .min_by_key(|(_, entry)| (entry.worst, entry.last_seen))
                .map(|(at, _)| at)
            else {
                continue;
            };
            log.entries.remove(least);
        }
        // An alert is a thing that happened, not a state: never "still so".
        log.entries.push(Entry {
            subject,
            kind: away_kind,
            worst: level,
            first_seen: now,
            last_seen: now,
            times: intrusion.times,
            still: false,
        });
    }
}

/// A change seen while watching.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// New, or worse than before.
    Raised {
        subject: String,
        kind: AwayKind,
        level: Level,
    },
    /// Fine for [`CLEAR_SECONDS`] (it was looked at and is fine).
    Cleared { word: &'static str, subject: String },
}

/// Adds changes to the log: merged by what they are about, at most
/// [`MAX_AWAY_ITEMS`] (the oldest cleared ones make room first).
pub fn record(log: &mut Log, changes: &[Change], now: i64) {
    for change in changes {
        match change {
            Change::Raised {
                subject,
                kind,
                level,
            } => {
                let word = kind_word(*kind);
                if let Some(entry) = log
                    .entries
                    .iter_mut()
                    .find(|entry| kind_word(entry.kind) == word && entry.subject == *subject)
                {
                    if !entry.still {
                        entry.times = entry.times.saturating_add(1);
                    }
                    if *level >= entry.worst {
                        entry.worst = *level;
                        entry.kind = *kind;
                    }
                    entry.last_seen = now;
                    entry.still = true;
                    continue;
                }
                if log.entries.len() >= MAX_AWAY_ITEMS {
                    let Some(oldest_cleared) = log
                        .entries
                        .iter()
                        .enumerate()
                        .filter(|(_, entry)| !entry.still)
                        .min_by_key(|(_, entry)| entry.last_seen)
                        .map(|(at, _)| at)
                    else {
                        continue;
                    };
                    log.entries.remove(oldest_cleared);
                }
                log.entries.push(Entry {
                    subject: subject.clone(),
                    kind: *kind,
                    worst: *level,
                    first_seen: now,
                    last_seen: now,
                    times: 1,
                    still: true,
                });
            }
            Change::Cleared { word, subject } => {
                if let Some(entry) = log
                    .entries
                    .iter_mut()
                    .find(|entry| kind_word(entry.kind) == *word && entry.subject == *subject)
                {
                    entry.still = false;
                    entry.last_seen = now;
                }
            }
        }
    }
}

/// What the watcher remembers between looks.
#[derive(Default)]
pub struct Watcher {
    /// Each thing wrong now, by (kind word, subject): its level, and since
    /// when it has been fine (if it has).
    levels: HashMap<(&'static str, String), (Level, Option<i64>)>,
    /// Each sensor's readings over the last few minutes.
    heat: HashMap<String, Vec<(i64, f32)>>,
    containers: Vec<ghostship_proto::Container>,
}

impl Watcher {
    fn level(&self, word: &'static str, subject: &str) -> Option<Level> {
        self.levels
            .get(&(word, subject.to_string()))
            .map(|(level, _)| *level)
    }

    /// Looks at the machine: disks, sensors and containers judged (each
    /// only if it was read). The changes since the last look.
    pub fn look(
        &mut self,
        disks: Option<&[ghostship_proto::Disk]>,
        temperatures: Option<&[ghostship_proto::Temperature]>,
        containers: Option<&[ghostship_proto::Container]>,
        now: i64,
    ) -> Vec<Change> {
        let mut found: Vec<(String, AwayKind, Level)> = Vec::new();
        let mut looked: Vec<&'static str> = Vec::new();
        let name_ok = |name: &str| !name.is_empty() && name.chars().count() <= MAX_SUBJECT;
        if let Some(disks) = disks {
            looked.push("disk");
            for disk in disks.iter().filter(|disk| name_ok(&disk.name)) {
                let percent = conditions::disk_percent(disk.used, disk.total);
                if let Some(level) = conditions::disk_level(percent, self.level("disk", &disk.name))
                {
                    found.push((disk.name.clone(), AwayKind::Disk { percent }, level));
                }
            }
        }
        if let Some(temperatures) = temperatures {
            looked.push("temperature");
            for sensor in temperatures.iter().filter(|sensor| name_ok(&sensor.name)) {
                let readings = self.heat.entry(sensor.name.clone()).or_default();
                readings.push((now, sensor.celsius));
                readings.retain(|(at, _)| *at >= now - conditions::HOT_SECONDS);
            }
            self.heat
                .retain(|name, _| temperatures.iter().any(|sensor| &sensor.name == name));
            for (name, readings) in &self.heat {
                let before = self.level("temperature", name);
                if let Some(level) = conditions::hot_level(readings, now, before) {
                    let celsius = readings.last().map_or(0.0, |(_, c)| *c);
                    found.push((name.clone(), AwayKind::Temperature { celsius }, level));
                }
            }
        }
        if let Some(containers) = containers {
            looked.push("container");
            for container in containers
                .iter()
                .filter(|c| crate::containers::name_ok(&c.name))
            {
                let earlier = self.containers.iter().find(|c| c.name == container.name);
                let already = self.level("container", &container.name).is_some();
                if let Some(trouble) = conditions::container_trouble(earlier, container, already) {
                    found.push((
                        container.name.clone(),
                        AwayKind::Container { trouble },
                        Level::Warning,
                    ));
                }
            }
            self.containers = containers.to_vec();
        }
        let mut changes = Vec::new();
        for (subject, kind, level) in &found {
            let key = (kind_word(*kind), subject.clone());
            let before = self.levels.get(&key).map(|(level, _)| *level);
            if before.is_none_or(|before| *level > before) {
                changes.push(Change::Raised {
                    subject: subject.clone(),
                    kind: *kind,
                    level: *level,
                });
            }
            self.levels.insert(key, (*level, None));
        }
        // Fine now: only for what was looked at (a reading turned off isn't
        // "fixed"), and only once fine for a while (a crash loop isn't
        // many problems).
        let mut cleared = Vec::new();
        for ((word, subject), (_, fine_since)) in &mut self.levels {
            if !looked.contains(word)
                || found
                    .iter()
                    .any(|(s, k, _)| kind_word(*k) == *word && s == subject)
            {
                continue;
            }
            let since = *fine_since.get_or_insert(now);
            if now - since >= CLEAR_SECONDS {
                cleared.push((*word, subject.clone()));
            }
        }
        for (word, subject) in cleared {
            self.levels.remove(&(word, subject.clone()));
            changes.push(Change::Cleared { word, subject });
        }
        changes
    }
}

/// Watches the machine for as long as Ghostship runs; while away from
/// Bottleship, changes go in the log.
pub async fn watch(settings: crate::config::Settings) {
    let mut watcher = Watcher::default();
    let mut docker: Option<bollard::Docker> = None;
    let mut pods = ghostship_engine::pods::PodNames::default();
    let mut every = tokio::time::interval(Duration::from_secs(WATCH_SECONDS));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let Some(paired) = crate::config::Paired::load(&settings.state_file()) else {
            continue;
        };
        let mut current = settings.clone();
        current.allowed = paired.allowed(&settings);
        // Disk and sensor reads can hang on a stuck mount: off the async
        // threads.
        let reading = current.clone();
        let (disks, temperatures) = tokio::task::spawn_blocking(move || {
            (
                reading
                    .allows("disks")
                    .then(|| crate::stats::disks(&reading.disks_dir, &crate::stats::own_mounts())),
                reading
                    .allows("temperatures")
                    .then(|| crate::stats::temperatures(&reading.sys_dir)),
            )
        })
        .await
        .unwrap_or((None, None));
        let containers = if current.allows("containers") {
            if docker.is_none() {
                docker = crate::containers::connect(&current.socket)
                    .ok()
                    .map(|docker| docker.with_timeout(Duration::from_secs(20)));
            }
            match &docker {
                Some(docker) => match crate::containers::list(docker).await {
                    Ok(mut found) => {
                        // Podman says the health only in its own list.
                        pods.refresh(std::path::Path::new(&current.socket)).await;
                        pods.fill(&mut found);
                        Some(found)
                    }
                    Err(_) => None,
                },
                None => None,
            }
        } else {
            None
        };
        let now = crate::link::now();
        let changes = watcher.look(
            disks.as_deref(),
            temperatures.as_deref(),
            containers.as_deref(),
            now,
        );
        if changes.is_empty() {
            continue;
        }
        let _one = lock();
        // Something fixed is marked so in what is kept, even while connected
        // (a summary waiting to go never says "still so" for it).
        let cleared: Vec<Change> = changes
            .iter()
            .filter(|change| matches!(change, Change::Cleared { .. }))
            .cloned()
            .collect();
        if let Some(mut sending) = read::<Sending>(&sending_path(&settings.data))
            && !cleared.is_empty()
        {
            record(&mut sending.log, &cleared, now);
            write(&sending_path(&settings.data), &sending);
        }
        let away = away_now(now);
        let log_path = log_path(&settings.data);
        let existing: Option<Log> = read(&log_path);
        if !away && existing.is_none() {
            continue;
        }
        let mut log = existing.unwrap_or(Log {
            // From when Bottleship was last heard: the time away.
            since: match LAST_HEARD.load(Ordering::SeqCst) {
                0 => now,
                heard => heard.min(now),
            },
            ..Log::default()
        });
        record(&mut log, if away { &changes } else { &cleared }, now);
        write(&log_path, &log);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use ghostship_proto::conditions::Trouble;

    fn disk(used: u64) -> ghostship_proto::Disk {
        ghostship_proto::Disk {
            name: "system".into(),
            used,
            total: 100,
        }
    }

    fn temp_data(name: &str) -> PathBuf {
        let data =
            std::env::temp_dir().join(format!("ghostship-away-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        data
    }

    #[test]
    fn a_result_nothing_was_heard_after_is_kept() {
        let entry = |name: &str| UpdateEntry {
            request: None,
            container: name.to_string(),
            outcome: UpdateOutcome::Updated,
            message: String::new(),
        };
        let mut unheard = Unheard(Vec::new());
        unheard.sent(entry("heard"), 100);
        unheard.sent(entry("lost"), 140);
        unheard.sent(entry("never-sent"), 140);
        unheard.unsent(&entry("never-sent"), 140);
        // A ping well after the first, at the moment the second went.
        unheard.heard(140);
        let kept: Vec<String> = unheard
            .take()
            .into_iter()
            .map(|(_, one)| one.container)
            .collect();
        assert_eq!(kept, ["lost"]);
        assert!(unheard.take().is_empty());
    }

    #[test]
    fn changes_are_merged_never_repeated() {
        let mut watcher = Watcher::default();
        let mut log = Log::default();
        // Bad, worse, fine for 10 minutes, bad again.
        let mut at = 0;
        for used in [
            90, 96, 50, 50, 50, 50, 50, 50, 50, 50, 50, 50, 50, 50, 50, 50, 50, 50, 50, 50, 50, 50,
            90,
        ] {
            at += 30;
            let changes = watcher.look(Some(&[disk(used)]), None, None, at);
            record(&mut log, &changes, at);
        }
        assert_eq!(log.entries.len(), 1, "one line for the disk, however often");
        let entry = &log.entries[0];
        assert_eq!(entry.times, 2, "it came back once");
        assert_eq!(entry.worst, Level::Critical);
        assert!(matches!(entry.kind, AwayKind::Disk { percent } if percent > 95.0));
        assert!(entry.still);
        // A reading turned off isn't "fixed".
        assert!(watcher.look(None, None, None, at + 30).is_empty());
    }

    #[test]
    fn a_crash_loop_is_one_problem() {
        let c = |state: &str| ghostship_proto::Container {
            oom_killed: false,
            pod: None,
            protected: false,
            labels: Vec::new(),
            name: "sonarr".into(),
            image: "x".into(),
            state: state.into(),
            status: if state == "restarting" {
                "Restarting (1)".into()
            } else {
                "Up 1 second".into()
            },
            health: None,
            ports: vec![],
        };
        let mut watcher = Watcher::default();
        let mut log = Log::default();
        for (n, state) in ["restarting", "running"]
            .iter()
            .cycle()
            .take(20)
            .enumerate()
        {
            let at = i64::try_from(n).unwrap() * 30;
            let changes = watcher.look(None, None, Some(&[c(state)]), at);
            record(&mut log, &changes, at);
        }
        assert_eq!(
            log.entries[0].times, 1,
            "never fine for 5 minutes: one problem"
        );
    }

    #[test]
    fn the_log_has_limits_and_names_are_checked() {
        let mut log = Log::default();
        for n in 0..(MAX_AWAY_ITEMS + 10) {
            let raised = Change::Raised {
                subject: format!("c{n}"),
                kind: AwayKind::Container {
                    trouble: Trouble::Restarting,
                },
                level: Level::Warning,
            };
            record(&mut log, &[raised], i64::try_from(n).unwrap());
        }
        assert_eq!(log.entries.len(), MAX_AWAY_ITEMS);
        let long = ghostship_proto::Disk {
            name: "x".repeat(600),
            used: 99,
            total: 100,
        };
        assert!(
            Watcher::default()
                .look(Some(&[long]), None, None, 0)
                .is_empty()
        );
    }

    #[test]
    fn a_summary_is_kept_until_bottleship_has_it() {
        let data = temp_data("sending");
        note_update(&data, "sonarr", UpdateOutcome::PutBack, "put back", 5);
        let first = take_for_sending(&data, &[], true, true, 100).unwrap();
        assert_eq!(first.updates.len(), 1);
        // Not confirmed and nothing new: the same summary, same id.
        assert_eq!(
            take_for_sending(&data, &[], true, true, 120).unwrap().id,
            first.id
        );
        // With more in it: a new id (Bottleship may have stored the first).
        note_update(&data, "radarr", UpdateOutcome::Updated, "updated", 150);
        let again = take_for_sending(&data, &[], true, true, 200).unwrap();
        assert_ne!(again.id, first.id);
        assert_eq!(again.updates.len(), 2);
        kept(&data, again.id + 1);
        assert!(
            take_for_sending(&data, &[], true, true, 210).is_some(),
            "another id doesn't clear it"
        );
        kept(&data, again.id);
        assert!(take_for_sending(&data, &[], true, true, 220).is_none());
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn suricata_alerts_merge_by_rule_and_stopped_clears() {
        let intrusion = |times| Intrusion {
            kind: SecurityKind::Alert,
            subject: "ET SCAN test".into(),
            signature_id: 7,
            severity: 1,
            times,
        };
        let mut log = Log::default();
        record_suricata(&mut log, &[intrusion(3)], true, true, 10);
        record_suricata(&mut log, &[intrusion(2)], true, true, 20);
        assert_eq!(
            log.entries.len(),
            2,
            "one line for the rule, one for stopped"
        );
        let rule = log
            .entries
            .iter()
            .find(|entry| matches!(entry.kind, AwayKind::Intrusion { .. }))
            .unwrap();
        assert_eq!(rule.times, 5);
        assert_eq!(rule.worst, Level::Critical);
        assert!(!rule.still);
        let stopped = log
            .entries
            .iter()
            .find(|entry| entry.kind == AwayKind::SuricataStopped)
            .unwrap();
        assert!(stopped.still);
        // Back (even once Bottleship is reached): no longer "still so".
        record_suricata(&mut log, &[], false, false, 30);
        assert!(log.entries.iter().all(|entry| !entry.still));
        // Only sent where suricata is allowed.
        let data = temp_data("suricata");
        write(&log_path(&data), &log);
        assert!(
            take_for_sending(&data, &[], true, true, 40)
                .unwrap()
                .items
                .is_empty()
        );
        assert_eq!(
            take_for_sending(&data, &["suricata".to_string()], true, true, 50)
                .unwrap()
                .items
                .len(),
            2
        );
        forget(&data);
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_critical_alert_is_never_pushed_out_by_lesser_ones() {
        let rule = |n: u64, severity: u8| Intrusion {
            kind: SecurityKind::Alert,
            subject: format!("rule {n}"),
            signature_id: n,
            severity,
            times: 1,
        };
        let mut log = Log::default();
        // A critical one first, then a flood of lesser rules.
        record_suricata(&mut log, &[rule(1, 1)], false, true, 10);
        let flood: Vec<Intrusion> = (2..200).map(|n| rule(n, 3)).collect();
        record_suricata(&mut log, &flood, false, true, 20);
        let lines: Vec<&Entry> = log
            .entries
            .iter()
            .filter(|entry| matches!(entry.kind, AwayKind::Intrusion { .. }))
            .collect();
        assert_eq!(
            lines.len(),
            MAX_INTRUSION_LINES + 1,
            "20 rules and one count"
        );
        assert!(
            lines
                .iter()
                .any(|entry| entry.subject == "rule 1" && entry.worst == Level::Critical)
        );
        let other = lines
            .iter()
            .find(|entry| entry.subject == OTHER_RULES)
            .unwrap();
        assert_eq!(
            other.times,
            199 - u32::try_from(MAX_INTRUSION_LINES).unwrap()
        );
        // A full log of other things: lesser ones make room, critical ones
        // don't.
        let mut full = Log::default();
        for n in 0..MAX_AWAY_ITEMS {
            full.entries.push(Entry {
                subject: format!("d{n}"),
                kind: AwayKind::Disk { percent: 99.0 },
                worst: if n == 0 {
                    Level::Warning
                } else {
                    Level::Critical
                },
                first_seen: 0,
                last_seen: i64::try_from(n).unwrap(),
                times: 1,
                still: false,
            });
        }
        record_suricata(&mut full, &[rule(5, 3)], false, true, 30);
        assert!(full.entries.iter().any(|entry| entry.subject == "rule 5"));
        assert!(!full.entries.iter().any(|entry| entry.subject == "d0"));
        record_suricata(&mut full, &[rule(6, 3)], false, true, 40);
        let critical = full
            .entries
            .iter()
            .filter(|entry| entry.worst == Level::Critical)
            .count();
        assert_eq!(
            critical,
            MAX_AWAY_ITEMS - 1,
            "no critical line goes for a warning"
        );
        assert_eq!(full.entries.len(), MAX_AWAY_ITEMS);
    }

    #[test]
    fn suricata_lines_wait_for_a_bottleship_that_knows_them() {
        let data = temp_data("security-wanted");
        let suricata = vec!["suricata".to_string(), "disks".to_string()];
        let mut log = Log::default();
        record(
            &mut log,
            &[Change::Raised {
                subject: "system".into(),
                kind: AwayKind::Disk { percent: 97.0 },
                level: Level::Critical,
            }],
            10,
        );
        record_suricata(
            &mut log,
            &[Intrusion {
                kind: SecurityKind::Alert,
                subject: "ET SCAN test".into(),
                signature_id: 7,
                severity: 1,
                times: 3,
            }],
            true,
            true,
            10,
        );
        write(&log_path(&data), &log);
        // An older Bottleship: only the disk goes; Suricata's lines wait.
        let old = take_for_sending(&data, &suricata, false, true, 20).unwrap();
        assert_eq!(old.items.len(), 1);
        assert!(matches!(old.items[0].kind, AwayKind::Disk { .. }));
        let text = serde_json::to_string(&FromGhostship::Away(old.clone())).unwrap();
        assert!(
            !text.contains("intrusion") && !text.contains("suricata_stopped"),
            "{text}"
        );
        kept(&data, old.id);
        // Another older one: still nothing of Suricata's.
        assert!(take_for_sending(&data, &suricata, false, true, 30).is_none());
        // One that knows them: they go.
        let new = take_for_sending(&data, &suricata, true, true, 40).unwrap();
        assert_eq!(new.items.len(), 2);
        assert!(
            new.items
                .iter()
                .any(|item| matches!(item.kind, AwayKind::Intrusion { .. }))
        );
        assert!(
            new.items
                .iter()
                .any(|item| item.kind == AwayKind::SuricataStopped)
        );
        // Waiting to be confirmed, then an older Bottleship again: taken
        // back out, with a new id (it isn't the same summary).
        let back = take_for_sending(&data, &suricata, false, true, 50);
        assert!(back.is_none(), "nothing else in it");
        let again = take_for_sending(&data, &suricata, true, true, 60).unwrap();
        assert_eq!(again.items.len(), 2);
        assert_ne!(again.id, new.id);
        forget(&data);
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn only_what_is_still_allowed_is_sent() {
        let data = temp_data("allowed");
        let mut log = Log {
            since: 0,
            ..Log::default()
        };
        record(
            &mut log,
            &[Change::Raised {
                subject: "system".into(),
                kind: AwayKind::Disk { percent: 97.0 },
                level: Level::Critical,
            }],
            10,
        );
        write(&log_path(&data), &log);
        assert!(
            take_for_sending(&data, &[], true, true, 20)
                .unwrap()
                .items
                .is_empty()
        );
        assert_eq!(
            take_for_sending(&data, &["disks".to_string()], true, true, 30)
                .unwrap()
                .items
                .len(),
            1
        );
        forget(&data);
        assert!(take_for_sending(&data, &["disks".to_string()], true, true, 40).is_none());
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_result_the_sessions_end_kept_is_not_kept_twice() {
        let mut unheard = Unheard(Vec::new());
        let entry = UpdateEntry {
            container: "web".to_string(),
            outcome: UpdateOutcome::PutBack,
            message: String::new(),
            request: Some(7),
        };
        unheard.sent(entry.clone(), 1);
        assert!(unheard.unsent(&entry, 1), "still this one's to keep");
        unheard.sent(entry.clone(), 1);
        unheard.take();
        assert!(!unheard.unsent(&entry, 1), "the session's end has it");
    }

    #[test]
    fn an_update_cut_short_by_a_restart_is_told_once() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        let earlier = |request: u64, container: &str| Running {
            run: *RUN ^ 1,
            request,
            container: container.to_string(),
            changing: false,
            done: None,
        };
        keep_running(
            &data,
            &[earlier(3, "web"), earlier(4, "db"), earlier(5, "waiting")],
        );
        // One still being done by this start is left alone.
        note_running(&data, 6, "now");

        let ended = (
            "web".to_string(),
            UpdateOutcome::PutBack,
            "put back".to_string(),
        );
        end_cut_short(&data, Some(ended), Some("waiting"), 100);
        end_cut_short(&data, None, Some("waiting"), 110);

        let log: Log = read(&log_path(&data)).unwrap();
        let told: Vec<(&str, UpdateOutcome, Option<u64>)> = log
            .updates
            .iter()
            .map(|one| (one.container.as_str(), one.outcome, one.request))
            .collect();
        assert_eq!(
            told,
            [
                ("web", UpdateOutcome::PutBack, Some(3)),
                ("db", UpdateOutcome::NotUpdated, Some(4)),
            ]
        );
        let kept: Vec<Running> = read(&running_path(&data)).unwrap();
        let left: Vec<u64> = kept.iter().map(|one| one.request).collect();
        assert_eq!(left, [5, 6]);
    }

    #[test]
    fn a_journal_with_nothing_noted_is_still_told() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        let ended = (
            "web".to_string(),
            UpdateOutcome::PutBack,
            "put back".to_string(),
        );
        end_cut_short(&data, Some(ended), None, 100);
        let log: Log = read(&log_path(&data)).unwrap();
        assert_eq!(log.updates.len(), 1);
        assert_eq!(log.updates.first().unwrap().request, None);
    }

    #[test]
    fn request_ids_go_only_to_a_bottleship_that_reads_them() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        keep_update(
            &data,
            UpdateEntry {
                container: "web".to_string(),
                outcome: UpdateOutcome::PutBack,
                message: "put back".to_string(),
                request: Some(9),
            },
            5,
        );
        let old = summary_to_send(&data, &[], false, 10).unwrap();
        // 0.0.6 refuses a field it doesn't know.
        assert!(!serde_json::to_string(&old).unwrap().contains("request"));
        let new = summary_to_send(&data, &[], true, 20).unwrap();
        assert!(
            serde_json::to_string(&new)
                .unwrap()
                .contains("\"request\":9")
        );
    }

    #[test]
    fn a_restart_says_only_what_it_knows_of_an_update() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        let earlier = |request: u64, container: &str, done| Running {
            run: *RUN ^ 1,
            request,
            container: container.to_string(),
            changing: request == 1,
            done,
        };
        let back = Some((UpdateOutcome::PutBack, "put back".to_string()));
        keep_running(
            &data,
            &[
                earlier(1, "quad", None),
                earlier(2, "web", back),
                earlier(3, "db", None),
            ],
        );
        // "quad" had restarted its quadlet: no journal says how it went.
        end_cut_short(&data, None, None, 100);
        let log: Log = read(&log_path(&data)).unwrap();
        let told: Vec<(&str, UpdateOutcome)> = log
            .updates
            .iter()
            .map(|one| (one.container.as_str(), one.outcome))
            .collect();
        assert_eq!(
            told,
            [
                ("quad", UpdateOutcome::Broken),
                ("web", UpdateOutcome::PutBack),
                ("db", UpdateOutcome::NotUpdated),
            ]
        );
        assert!(
            log.updates
                .first()
                .unwrap()
                .message
                .ends_with("check it by hand")
        );
        assert!(!running_path(&data).exists());
    }

    #[test]
    fn a_result_keeps_its_note_until_bottleship_has_it() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        note_running(&data, 11, "web");
        running_done(&data, 11, UpdateOutcome::Updated, "updated web");
        let kept: Vec<Running> = read(&running_path(&data)).unwrap();
        assert_eq!(
            kept.first().unwrap().done,
            Some((UpdateOutcome::Updated, "updated web".to_string()))
        );
        let mut unheard = Unheard(Vec::new());
        unheard.sent(
            UpdateEntry {
                container: "web".to_string(),
                outcome: UpdateOutcome::Updated,
                message: String::new(),
                request: Some(11),
            },
            50,
        );
        assert!(unheard.heard(51).is_empty(), "it may be in a dead link");
        assert_eq!(unheard.heard(50 + HEARD_AFTER), [11]);
    }

    #[tokio::test]
    async fn an_earlier_update_says_nothing_of_the_next() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        // "web" was updated, and the end of it told.
        note_running(&data, 21, "web");
        note_changing(&data, 21).unwrap();
        tell_update(
            &data,
            Some(21),
            "web",
            UpdateOutcome::Updated,
            "updated web".to_string(),
            false,
        )
        .await;
        // Then an Edit of it, cut short while downloading.
        keep_running(
            &data,
            &[Running {
                run: *RUN ^ 1,
                request: 22,
                container: "web".to_string(),
                changing: false,
                done: None,
            }],
        );
        std::fs::remove_file(log_path(&data)).ok();
        end_cut_short(&data, None, None, 100);
        let log: Log = read(&log_path(&data)).unwrap();
        assert_eq!(
            log.updates.first().unwrap().outcome,
            UpdateOutcome::NotUpdated
        );
    }

    #[test]
    fn a_change_is_noted_on_its_own_request_only() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        // Two of "web": one at work, one to be refused.
        note_running(&data, 31, "web");
        note_running(&data, 32, "web");
        changing_of(&data, 31)().unwrap();
        running_done(&data, 32, UpdateOutcome::NotUpdated, "busy");
        let kept: Vec<Running> = read(&running_path(&data)).unwrap();
        let changing: Vec<(u64, bool)> =
            kept.iter().map(|one| (one.request, one.changing)).collect();
        assert_eq!(changing, [(31, true), (32, false)]);
    }
}
