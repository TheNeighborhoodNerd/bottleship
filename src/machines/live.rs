//! The live channels to connected Ghostships: pairing, sessions and the hub
//! that sends to them (#138: split out of `machines/mod.rs`, unchanged).

use super::*;
use ghostship_proto::passkey::{Approval, ApprovedRequest, Key, MAX_KEYS};

pub(super) type Place = (std::path::PathBuf, String);

/// A connection's number, and where its requests go.
pub(super) type Open = (u64, mpsc::Sender<ToGhostship>);
/// The open channel of each connected Ghostship, for the whole process (by
/// data folder and machine).
pub(super) static OPEN: std::sync::LazyLock<Mutex<HashMap<Place, Open>>> =
    std::sync::LazyLock::new(Mutex::default);
pub(super) static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
/// Connected Ghostships that apply container alert rules (their Hello lists
/// [`ghostship_proto::alerts::FEATURE_ALERT_RULES`]): only these are sent
/// rules (an older one would end the session on a message it doesn't know).
pub(super) static RULES_KNOWN: std::sync::LazyLock<Mutex<std::collections::HashSet<Place>>> =
    std::sync::LazyLock::new(Mutex::default);
/// Pairing attempts lately, for the whole process.
pub(super) static PAIRING: std::sync::LazyLock<Mutex<VecDeque<Instant>>> =
    std::sync::LazyLock::new(Mutex::default);
/// Wrong pairing tries lately, by code id and counted address.
pub(super) static WRONG_FROM: std::sync::LazyLock<Mutex<WrongFrom>> =
    std::sync::LazyLock::new(Mutex::default);

pub(super) type WrongFrom = HashMap<(String, String), Vec<Instant>>;

/// Whether this address may still try this code. Tries older than a code
/// lives are forgotten.
pub(super) fn address_may_try(
    tries: &mut WrongFrom,
    code_id: &str,
    from: &str,
    now: Instant,
) -> bool {
    let lives = Duration::from_secs(u64::try_from(CODE_MINUTES * 60).unwrap_or(600));
    tries.retain(|_, at| {
        at.retain(|then| now.duration_since(*then) < lives);
        !at.is_empty()
    });
    tries
        .get(&(code_id.to_string(), from.to_string()))
        .map_or(0, Vec::len)
        < CODE_TRIES_PER_ADDRESS
}

pub(super) fn note_wrong_from(tries: &mut WrongFrom, code_id: &str, from: &str, now: Instant) {
    tries
        .entry((code_id.to_string(), from.to_string()))
        .or_default()
        .push(now);
}

/// When it was kept, whether it was done, and its words.
pub(super) type Shown = (Instant, bool, String);
/// Answers kept a few minutes for the page that shows them after a
/// redirect, by a random token (so nothing from a Ghostship goes in an
/// address).
pub(super) static SHOWN: std::sync::LazyLock<Mutex<HashMap<String, Shown>>> =
    std::sync::LazyLock::new(Mutex::default);

/// Keeps an answer to show once; gives the token for the page's address.
pub fn keep_answer(ok: bool, words: String) -> String {
    let Ok(token) = crate::auth::new_token() else {
        return String::new();
    };
    let mut shown = SHOWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    shown.retain(|_, (at, _, _)| at.elapsed() < Duration::from_secs(300));
    if shown.len() < 1000 {
        shown.insert(token.clone(), (Instant::now(), ok, words));
    }
    token
}

/// The answer kept under `token`, once.
pub fn take_answer(token: &str) -> Option<(bool, String)> {
    if token.is_empty() {
        return None;
    }
    SHOWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(token)
        .filter(|(at, _, _)| at.elapsed() < Duration::from_secs(300))
        .map(|(_, ok, words)| (ok, words))
}

/// A request waiting for its answer: which machine it went to, and where
/// the answer goes.
pub(super) type Waiting = (Place, tokio::sync::oneshot::Sender<Reply>);

/// A value shown on purpose (C5 Task 7): its `Debug` never prints it, so
/// no log line or error message can carry it.
pub struct Revealed(pub String);

impl std::fmt::Debug for Revealed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Revealed(hidden)")
    }
}

/// What came back for a waiting request.
#[derive(Debug)]
pub(super) enum Reply {
    Result(bool, String),
    Lines(Vec<ghostship_proto::LogLine>),
    /// C1: one container's details, cleaned again here.
    Details(Box<ghostship_proto::inspect::ContainerDetails>),
    /// C5: the engine's own inspect answer, hidden again here, and `cut`.
    Raw(Box<serde_json::Value>, bool),
    /// C5 Task 7: one shown value, never printed (see [`Revealed`]).
    Revealed(Revealed),
    /// C5: a container's processes, cleaned again here.
    Processes(ghostship_proto::processes::ProcessList),
    /// C1: one container's use now.
    Live(ghostship_proto::inspect::ContainerLive),
    /// A part of the host itself, cleaned again here.
    System(Box<ghostship_proto::system::SystemPart>),
    /// The 1 minute view's reading of the host.
    HostLive(Box<ghostship_proto::host_live::HostLive>),
    /// C1: every page of a storage answer, in order.
    StoragePages(Vec<ghostship_proto::storage::StoragePage>),
    /// C1: what a removal did.
    Pruned(ghostship_proto::storage::Pruned),
    /// C1: every page of a log search, in order.
    LogPages(Vec<ghostship_proto::logs::LogsPage>),
    /// C5: the machine's pods.
    Pods(Vec<ghostship_proto::podman::Pod>),
    /// C3: every page of a stack's files, in order (never stored).
    StackFilePages(Vec<ghostship_proto::stacks::StackFilesPage>),
    /// C3: what a stack write or action did.
    StackDone(Box<ghostship_proto::stacks::StackDone>),
    /// C5 Task 11: the engine's events, cleaned again here, and `cut`.
    Events(Vec<ghostship_proto::events::EngineEvent>, bool),
    /// C5 Task 9: search hits (cleaned again here), a download's size or page.
    Images(ghostship_proto::images::ImagesDone),
    AppFiles(ghostship_proto::app_files::AppFilesDone),
    ImportFiles(ghostship_proto::import_files::Done),
    /// C5 Task 14: the machine's own templates (cleaned again here), or one's text.
    Templates(ghostship_proto::custom_templates::TemplatesDone),
    /// C5 Task 12: the machine's engine, cleaned again here.
    EngineInfo(Box<ghostship_proto::engine_info::EngineInfo>),
    OwnFile(Box<ghostship_proto::own_file::OwnFile>),
    /// "Update Ghostship": started, or why not.
    OwnUpdate(Option<ghostship_proto::self_update::Blocked>),
}
/// The passkeys a host accepts (public `pk1:` lines) and the number the next
/// approval must name (#610).
#[derive(Debug, Clone, Default)]
pub struct HostPasskeys {
    pub keys: Vec<String>,
    pub once: Option<String>,
    /// `keys` is every key the host holds. Not before it has said them, nor
    /// when some were cut or unreadable.
    pub all: bool,
}

/// Kept in memory only: the host says it again on every connection.
static PASSKEYS: std::sync::LazyLock<Mutex<HashMap<Place, HostPasskeys>>> =
    std::sync::LazyLock::new(Mutex::default);

/// Whether each host's own code is set up, as it said on this connection
/// (#622). In memory only, like [`PASSKEYS`].
static CODE_READY: std::sync::LazyLock<Mutex<HashMap<Place, bool>>> =
    std::sync::LazyLock::new(Mutex::default);

/// The [`ghostship_proto::CODE_ONLY_WORDS`] each host's own code can turn on
/// and off, as it said on this connection (#628). In memory only, like
/// [`PASSKEYS`].
static BY_CODE: std::sync::LazyLock<Mutex<HashMap<Place, Vec<String>>>> =
    std::sync::LazyLock::new(Mutex::default);

fn keep_by_code(db: &Db, machine: &str, words: Option<&[String]>) {
    let place = (db.data_dir().to_path_buf(), machine.to_string());
    let mut known = BY_CODE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match words {
        Some(words) => known.insert(
            place,
            ghostship_proto::CODE_ONLY_WORDS
                .iter()
                .filter(|word| words.iter().any(|one| one == *word))
                .map(|word| (*word).to_string())
                .collect(),
        ),
        None => known.remove(&place),
    };
}

fn keep_code_ready(db: &Db, machine: &str, ready: Option<bool>) {
    let place = (db.data_dir().to_path_buf(), machine.to_string());
    let mut known = CODE_READY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match ready {
        Some(ready) => known.insert(place, ready),
        None => known.remove(&place),
    };
}

/// What a Ghostship that checks approvals just said (#610), cut to size.
fn keep_passkeys(db: &Db, machine: &str, keys: &[String], once: Option<&str>) {
    if let Some(entry) = PASSKEYS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_mut(&(db.data_dir().to_path_buf(), machine.to_string()))
    {
        entry.keys = keys
            .iter()
            .filter(|line| Key::parse(line).is_some())
            .take(MAX_KEYS)
            .cloned()
            .collect();
        entry.all = entry.keys.len() == keys.len();
        entry.once = once.filter(|once| once.len() <= 128).map(str::to_string);
    }
}

/// Requests waiting for their answer, by id (process-wide).
pub(super) static WAITING: std::sync::LazyLock<Mutex<HashMap<u64, Waiting>>> =
    std::sync::LazyLock::new(Mutex::default);
/// Starts somewhere new each time: a Ghostship may say an id back long
/// after, and it must not name a request made since a restart.
pub(super) static NEXT_REQUEST: std::sync::LazyLock<std::sync::atomic::AtomicU64> =
    std::sync::LazyLock::new(|| {
        let mut bytes = [0u8; 4];
        // Without randomness: from 1, as ever.
        let start = getrandom::fill(&mut bytes).map_or(0, |()| u32::from_le_bytes(bytes));
        std::sync::atomic::AtomicU64::new((u64::from(start) << 16) + 1)
    });

fn next_request() -> u64 {
    NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
/// How long Bottleship waits for a Ghostship's answer.
pub const ANSWER_SECONDS: u64 = 30;

/// What became of a request to a Ghostship.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Done(String),
    Refused(String),
    /// It isn't connected.
    NotConnected,
    /// No answer in time: it may or may not have happened.
    NoAnswer,
}

/// Bottleship's side of every Ghostship connection. Cheap to make.
#[derive(Clone)]
pub struct Hub {
    db: Db,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub").finish_non_exhaustive()
    }
}

impl Hub {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub(super) fn place(&self, machine: &str) -> Place {
        (self.db.data_dir().to_path_buf(), machine.to_string())
    }

    /// Whether the machine's Ghostship is connected now.
    pub fn is_connected(&self, machine: &str) -> bool {
        OPEN.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(&self.place(machine))
    }

    /// Sends a request to a connected Ghostship. False if it isn't connected.
    pub fn send(&self, machine: &str, request: ToGhostship) -> bool {
        let sender = OPEN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&self.place(machine))
            .map(|(_, sender)| sender.clone());
        sender.is_some_and(|sender| sender.try_send(request).is_ok())
    }

    /// Sends every connected Ghostship that applies them its container alert
    /// rules again (after they changed). Machines not connected get theirs
    /// when they connect.
    pub async fn send_alert_rules(&self) {
        let machines: Vec<String> = {
            let known = RULES_KNOWN
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let open = OPEN
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            known
                .iter()
                .filter(|place| place.0 == self.db.data_dir() && open.contains_key(*place))
                .map(|place| place.1.clone())
                .collect()
        };
        for machine in machines {
            let (id, now) = (machine.clone(), crate::web::now());
            let rules = self
                .db
                .read(move |db| alert_rules::watch_rules_for(db, &id, now))
                .await;
            if let Ok(rules) = rules {
                self.send(&machine, ToGhostship::WatchRules(rules));
            }
        }
    }

    /// A new connection for the machine; an older one (if any) is dropped.
    fn open(&self, machine: &str) -> (u64, mpsc::Receiver<ToGhostship>) {
        let (sender, receiver) = mpsc::channel(8);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        OPEN.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(self.place(machine), (number, sender));
        // A host that comes back before its old connection was seen to be
        // gone: what was asked on that one is never answered on this one.
        self.stop_waiting(machine);
        (number, receiver)
    }

    /// Sends a request that is answered and waits for the answer. `make`
    /// gets the request's id.
    pub async fn ask(&self, machine: &str, make: impl FnOnce(u64) -> ToGhostship) -> Answer {
        self.ask_as(next_request(), machine, make).await
    }

    /// [`Hub::ask`] under an id already taken.
    async fn ask_as(
        &self,
        id: u64,
        machine: &str,
        make: impl FnOnce(u64) -> ToGhostship,
    ) -> Answer {
        match self.ask_reply_as(id, machine, ANSWER_SECONDS, make).await {
            Ok(Reply::Result(true, said)) => Answer::Done(said),
            Ok(Reply::Result(false, why)) => Answer::Refused(why),
            Ok(_) => Answer::Done(String::new()),
            Err(answer) => answer,
        }
    }

    /// A container's newest log lines (after `since`), or why not.
    pub async fn logs(
        &self,
        machine: &str,
        container: &str,
        since_ns: i64,
        lines: u32,
    ) -> Result<Vec<ghostship_proto::LogLine>, Answer> {
        let container = container.to_string();
        let asked = self
            .ask_reply(machine, |id| {
                ToGhostship::Logs(ghostship_proto::LogsRequest {
                    id,
                    at: crate::web::now(),
                    container,
                    since_ns,
                    lines,
                })
            })
            .await;
        match asked {
            Ok(Reply::Lines(lines)) => Ok(lines),
            Ok(Reply::Result(_, why)) => Err(Answer::Refused(why)),
            Ok(_) => Err(Answer::NoAnswer),
            Err(answer) => Err(answer),
        }
    }

    pub(super) async fn ask_reply(
        &self,
        machine: &str,
        make: impl FnOnce(u64) -> ToGhostship,
    ) -> Result<Reply, Answer> {
        self.ask_reply_within(machine, ANSWER_SECONDS, make).await
    }

    /// The database this hub reads machines from.
    pub(super) fn db(&self) -> &Db {
        &self.db
    }

    /// As `ask_reply`, waiting up to `seconds` (removal and a storage answer
    /// may take Ghostship up to two minutes).
    pub(super) async fn ask_reply_within(
        &self,
        machine: &str,
        seconds: u64,
        make: impl FnOnce(u64) -> ToGhostship,
    ) -> Result<Reply, Answer> {
        self.ask_reply_as(next_request(), machine, seconds, make)
            .await
    }

    /// [`Hub::ask_reply_within`] under an id already taken.
    async fn ask_reply_as(
        &self,
        id: u64,
        machine: &str,
        seconds: u64,
        make: impl FnOnce(u64) -> ToGhostship,
    ) -> Result<Reply, Answer> {
        let (tell, told) = tokio::sync::oneshot::channel();
        WAITING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, (self.place(machine), tell));
        // Removed however this ends (a dropped request included).
        struct Forget(u64);
        impl Drop for Forget {
            fn drop(&mut self) {
                WAITING
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&self.0);
            }
        }
        let _forget = Forget(id);
        let answer = if !self.send(machine, make(id)) {
            Err(Answer::NotConnected)
        } else {
            match tokio::time::timeout(Duration::from_secs(seconds), told).await {
                Ok(Ok(reply)) => Ok(reply),
                _ => Err(Answer::NoAnswer),
            }
        };
        WAITING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id);
        answer
    }

    /// Start, stop or restart a container on a machine.
    pub async fn act(&self, machine: &str, action: ContainerAction, container: &str) -> Answer {
        self.act_as(next_request(), machine, action, container)
            .await
    }

    async fn act_as(
        &self,
        request: u64,
        machine: &str,
        action: ContainerAction,
        container: &str,
    ) -> Answer {
        let is_update = action == ContainerAction::Update;
        if is_update {
            expect_update(machine, container);
        }
        let asked_for = container.to_string();
        let container = container.to_string();
        let answer = self
            .ask_as(request, machine, |id| {
                ToGhostship::Action(ActionRequest {
                    id,
                    at: crate::web::now(),
                    action,
                    container,
                })
            })
            .await;
        // Refused or never heard: no outcome will follow.
        if is_update && !matches!(answer, Answer::Done(_) | Answer::NoAnswer) {
            forget_update(machine, &asked_for);
        }
        answer
    }

    /// Open a console (C5 Task 8) for a claimed place
    /// ([`super::consoles::claim`]).
    pub async fn terminal_open(
        &self,
        machine: &str,
        session: &str,
        asked: &super::consoles::Asked,
        rows: u16,
        cols: u16,
    ) -> Answer {
        let open = ghostship_proto::terminal::TerminalOpen {
            id: 0,
            at: crate::web::now(),
            session: session.to_string(),
            container: asked.container.clone(),
            kind: asked.kind,
            command: asked.command.clone(),
            user: asked.user.clone(),
            rows,
            cols,
        };
        self.ask(machine, |id| {
            ToGhostship::TerminalOpen(ghostship_proto::terminal::TerminalOpen { id, ..open })
        })
        .await
    }

    /// Typing, a new size or closing, for an open console (no answer).
    pub fn terminal_send(&self, machine: &str, message: ToGhostship) -> bool {
        self.send(machine, message)
    }

    /// Make a container, or make one again with new settings (C5 Task 4):
    /// `changed` names the settings an Edit changes, `None` for a new one.
    /// Answered when it starts; the outcome follows like an update's (in
    /// the activity log, alerts if put back or broken).
    pub async fn create(
        &self,
        machine: &str,
        spec: ghostship_proto::create::ContainerSpec,
        from: Option<String>,
        edit: Option<(Vec<String>, ghostship_proto::create::Removed)>,
        start: bool,
    ) -> Answer {
        let name = spec.name.clone();
        expect_update(machine, &name);
        let replace = edit.is_some();
        let (changed, removed) = match edit {
            Some((changed, removed)) => (Some(changed), removed),
            None => (None, ghostship_proto::create::Removed::default()),
        };
        let request = next_request();
        if replace {
            super::note_remake(machine, request);
        }
        let answer = self
            .ask_as(request, machine, |id| {
                ToGhostship::ContainerCreate(Box::new(ghostship_proto::create::CreateRequest {
                    changed,
                    removed,
                    id,
                    at: crate::web::now(),
                    spec,
                    from,
                    replace,
                    start,
                }))
            })
            .await;
        if !matches!(answer, Answer::Done(_) | Answer::NoAnswer) {
            forget_update(machine, &name);
        }
        answer
    }

    /// Make a container again from its own settings (C5 Task 4), like
    /// [`Hub::create`].
    pub async fn recreate(&self, machine: &str, container: &str, pull: bool) -> Answer {
        self.recreate_as(next_request(), machine, container, pull)
            .await
    }

    async fn recreate_as(
        &self,
        request: u64,
        machine: &str,
        container: &str,
        pull: bool,
    ) -> Answer {
        expect_update(machine, container);
        super::note_remake(machine, request);
        let asked_for = container.to_string();
        let container = container.to_string();
        let answer = self
            .ask_as(request, machine, |id| {
                ToGhostship::Recreate(ghostship_proto::create::RecreateRequest {
                    id,
                    at: crate::web::now(),
                    container,
                    pull,
                })
            })
            .await;
        if !matches!(answer, Answer::Done(_) | Answer::NoAnswer) {
            forget_update(machine, &asked_for);
        }
        answer
    }

    /// [`Hub::recreate`], and waits for its outcome as
    /// [`Hub::act_and_wait`] does.
    pub async fn recreate_and_wait(&self, machine: &str, container: &str, pull: bool) -> Answer {
        let (answer, outcome) = self.recreate_started(machine, container, pull).await;
        self.outcome(answer, outcome).await
    }

    /// [`Hub::recreate`], with its place in line for the outcome.
    pub async fn recreate_started(
        &self,
        machine: &str,
        container: &str,
        pull: bool,
    ) -> (Answer, Outcome) {
        let request = next_request();
        let outcome = self.await_update(machine, container, request);
        let answer = self.recreate_as(request, machine, container, pull).await;
        (answer, outcome)
    }

    /// An update's request, with its place in line for the outcome.
    pub async fn update_started(&self, machine: &str, container: &str) -> (Answer, Outcome) {
        let request = next_request();
        let outcome = self.await_update(machine, container, request);
        let answer = self
            .act_as(request, machine, ContainerAction::Update, container)
            .await;
        (answer, outcome)
    }

    /// Waits in line for the outcome of `request`; called before it is sent.
    fn await_update(&self, machine: &str, container: &str, request: u64) -> Outcome {
        let connection = OPEN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&self.place(machine))
            .map_or(0, |(number, _)| *number);
        await_update(machine, container, request, connection)
    }

    /// What came of an update that `answer` says started (or didn't).
    pub async fn outcome(&self, answer: Answer, outcome: Outcome) -> Answer {
        outcome_of(answer, outcome).await.0
    }

    /// [`Hub::outcome`], and whether a person has to look: see [`answered`].
    pub async fn outcome_told(&self, answer: Answer, outcome: Outcome) -> (Answer, bool) {
        outcome_of(answer, outcome).await
    }

    /// Rename or remove a container (C5 Task 2).
    pub async fn change(
        &self,
        machine: &str,
        container: &str,
        change: ghostship_proto::ContainerChange,
    ) -> Answer {
        let container = container.to_string();
        self.ask(machine, |id| {
            ToGhostship::ContainerChange(ghostship_proto::ChangeRequest {
                id,
                at: crate::web::now(),
                container,
                change,
            })
        })
        .await
    }

    /// [`Hub::act`], and for an update, waits for its outcome too (up to
    /// [`UPDATE_ANSWER_SECONDS`]), so a bulk run starts the next update on
    /// the machine only after this one ended (Ghostship does one at a time).
    pub async fn act_and_wait(
        &self,
        machine: &str,
        action: ContainerAction,
        container: &str,
    ) -> Answer {
        self.act_and_wait_told(machine, action, container).await.0
    }

    /// [`Hub::act_and_wait`], and whether a person has to look: see
    /// [`answered`].
    pub async fn act_and_wait_told(
        &self,
        machine: &str,
        action: ContainerAction,
        container: &str,
    ) -> (Answer, bool) {
        if action != ContainerAction::Update {
            return (self.act(machine, action, container).await, false);
        }
        let (answer, outcome) = self.update_started(machine, container).await;
        outcome_of(answer, outcome).await
    }

    /// Asks a machine to wake a device (step 52, f154). Only a Ghostship that
    /// knows the request is ever sent it.
    pub async fn wake(&self, machine: &str, mac: &str) -> Answer {
        let mac = mac.to_string();
        self.ask(machine, |id| {
            ToGhostship::Wake(ghostship_proto::services::WakeRequest {
                id,
                at: crate::web::now(),
                mac,
            })
        })
        .await
    }

    /// Starts, stops or restarts a system service on a machine (step
    /// 49d-2). Only a Ghostship that lists `units` is ever sent it (the
    /// session drops it for any other). A stop is noted first, so the
    /// service going down isn't alerted as stopping by itself.
    pub async fn unit_act(
        &self,
        machine: &str,
        action: ghostship_proto::units::UnitAction,
        unit: &str,
    ) -> Answer {
        use ghostship_proto::units::UnitAction;
        let restarts_or_stops = action != UnitAction::Start;
        if restarts_or_stops {
            units::note_asked(machine, unit, crate::web::now());
        }
        let unit_name = unit.to_string();
        let answer = self
            .ask(machine, |id| {
                ToGhostship::UnitAction(ghostship_proto::units::UnitActionRequest {
                    id,
                    at: crate::web::now(),
                    action,
                    unit: unit_name,
                })
            })
            .await;
        // Refused (that includes a failed action) or never sent: it wasn't
        // stopped by this. Done: the next report that shows it running ends
        // the ask, so a later real stop is told even if the machine's clock
        // is behind (#185). No answer in time: it may still be stopping, so
        // the ask stays until a report shows it started after it.
        if restarts_or_stops {
            match answer {
                Answer::Refused(_) | Answer::NotConnected => units::forget_asked(machine, unit),
                Answer::Done(_) => units::answered_asked(machine, unit),
                Answer::NoAnswer => {}
            }
        }
        answer
    }

    /// A code was refused: counted per machine; at Ghostship's own limit (5
    /// in 15 minutes) one alert goes out, within the machine's hourly limit.
    pub(super) async fn wrong_code(&self, machine: &str) {
        // Ghostship's limits: five in 15 minutes (changes refused a while),
        // ten in a day (refused until `ghostship unlock` on the machine).
        let reached = {
            let mut counts = WRONG_CODES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let times = counts.entry(machine.to_string()).or_default();
            times.retain(|at| at.elapsed() < Duration::from_secs(24 * 60 * 60));
            times.push(Instant::now());
            let lately = times
                .iter()
                .filter(|at| at.elapsed() < Duration::from_secs(15 * 60))
                .count();
            if times.len() == WRONG_CODES_A_DAY {
                Some(true)
            } else if lately == WRONG_CODES_LIMIT {
                Some(false)
            } else {
                None
            }
        };
        let Some(for_the_day) = reached else {
            return;
        };
        let (id, now) = (machine.to_string(), crate::web::now());
        // A security alert: recorded directly, not within the machine's
        // hourly allowance for warnings (it limits itself: once per limit).
        let raised = self
            .db
            .call(move |db| {
                let name = machine_name(db, &id)?;
                crate::events::record_about(
                    db,
                    crate::events::EventKind::MachineWarning,
                    &words::wrong_codes_alert(&name, for_the_day),
                    &[crate::events::HOST, id.as_str()].concat(),
                    false,
                    now,
                )
            })
            .await;
        if let Err(error) = raised {
            eprintln!("Bottleship couldn't raise the wrong-codes alert: {error}");
        }
    }

    /// Unlocks changes with an authenticator code (if one is given), then
    /// sets the allow list.
    pub async fn set_allowed(
        &self,
        machine: &str,
        code: Option<&str>,
        allowed: Vec<String>,
    ) -> Answer {
        if let Err(refused) = self.unlock(machine, code).await {
            return refused;
        }
        self.ask(machine, |id| {
            ToGhostship::SetAllowed(AllowedRequest {
                id,
                at: crate::web::now(),
                allowed,
            })
        })
        .await
    }

    /// Unlocks changes on the machine with an authenticator code, if one is
    /// given (none: it may still be open from an earlier code). A wrong code
    /// is counted here as for the allow list.
    pub(super) async fn unlock(&self, machine: &str, code: Option<&str>) -> Result<(), Answer> {
        if let Some(code) = code {
            let code = code.to_string();
            let unlocked = self
                .ask(machine, |id| {
                    ToGhostship::Unlock(UnlockRequest {
                        id,
                        at: crate::web::now(),
                        code,
                    })
                })
                .await;
            if !matches!(unlocked, Answer::Done(_)) {
                // A code Ghostship says was used already is not a wrong one
                // (#220); its own words, so a change there shows up here.
                if matches!(&unlocked, Answer::Refused(why) if why != ghostship_proto::CODE_USED_ALREADY)
                {
                    self.wrong_code(machine).await;
                }
                return Err(unlocked);
            }
            // A right code: Ghostship's own count starts again, and so does ours.
            WRONG_CODES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(machine);
        }
        Ok(())
    }

    /// What the connected Ghostship says about passkey approval (#610):
    /// `None` if it can't check one (older, or not connected).
    pub fn passkeys(&self, machine: &str) -> Option<HostPasskeys> {
        if !self.is_connected(machine) {
            return None;
        }
        PASSKEYS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&self.place(machine))
            .cloned()
    }

    /// Whether the host's own code is set up; `None` when it hasn't said
    /// (an older Ghostship, or not connected).
    pub fn code_ready(&self, machine: &str) -> Option<bool> {
        if !self.is_connected(machine) {
            return None;
        }
        CODE_READY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&self.place(machine))
            .copied()
    }

    /// Which of [`ghostship_proto::CODE_ONLY_WORDS`] the host's own code can
    /// turn on and off; `None` when it hasn't said (an older Ghostship, or
    /// not connected): then only the host's file does.
    pub fn by_code(&self, machine: &str) -> Option<Vec<String>> {
        if !self.is_connected(machine) {
            return None;
        }
        BY_CODE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&self.place(machine))
            .cloned()
    }

    /// Sends a new allow list a passkey approved; the host checks it.
    pub async fn set_allowed_approved(
        &self,
        machine: &str,
        approval: Approval,
        allowed: Vec<String>,
    ) -> Answer {
        if self.passkeys(machine).is_none() {
            return Answer::Refused(words::PASSKEY_GONE.to_string());
        }
        self.ask(machine, |id| {
            ToGhostship::ApproveAllowed(ApprovedRequest {
                id,
                at: crate::web::now(),
                allowed,
                approval,
            })
        })
        .await
    }

    /// Ends the machine's connection (if any), for example when it paired
    /// again with a new key.
    pub fn drop_connection(&self, machine: &str) {
        OPEN.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.place(machine));
    }

    fn close(&self, machine: &str, number: u64) {
        let mut open = OPEN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let place = self.place(machine);
        if open
            .get(&place)
            .is_some_and(|(current, _)| *current == number)
        {
            open.remove(&place);
            drop(open);
            self.stop_waiting(machine);
        }
    }

    /// Requests waiting on this machine end now ("no answer"), not after the
    /// full wait.
    fn stop_waiting(&self, machine: &str) {
        let place = self.place(machine);
        WAITING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|_, (waiting_on, _)| *waiting_on != place);
    }

    /// Removes a machine: tells its Ghostship to forget the keys (if it is
    /// connected), then forgets it here. The name, for the log.
    pub async fn remove(&self, machine: &str) -> Result<Option<String>, crate::db::DbError> {
        self.send(
            machine,
            ToGhostship::Forget(Ping {
                at: crate::web::now(),
            }),
        );
        // Give the request a moment to leave before the key goes.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let id = machine.to_string();
        let name = self.db.call(move |db| remove(db, &id)).await?;
        if let Some((_, sender)) = OPEN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.place(machine))
        {
            drop(sender);
        }
        Ok(name)
    }
}

pub(super) fn pairing_allowed() -> bool {
    let mut lately = PAIRING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = Instant::now();
    while lately
        .front()
        .is_some_and(|at| now.duration_since(*at) > Duration::from_secs(60))
    {
        lately.pop_front();
    }
    if lately.len() >= PAIRS_PER_MINUTE {
        return false;
    }
    lately.push_back(now);
    true
}

/// The longest one message may take to leave; a peer that stops reading is
/// dropped.
pub(super) const SEND_SECONDS: u64 = 10;
/// WebSockets in their handshake at once, for the whole process (each costs
/// memory). The whole handshake must finish within [`HANDSHAKE_SECONDS`].
pub const HANDSHAKES_AT_ONCE: usize = 16;
/// Of those, how many may come from outside the home network.
pub const OUTSIDE_AT_ONCE: usize = 10;
/// And how many one address (an IPv6 /64) may hold.
pub const PER_ADDRESS: usize = 3;
/// Whether a container list is kept. One that comes too soon is dropped,
/// unless an action or change asked from here still owes it: Ghostship sends
/// the list it left behind ahead of the answer, whenever that is.
fn take_list(too_soon: bool, owed: &mut u8) -> bool {
    if !too_soon {
        return true;
    }
    let due = *owed > 0;
    *owed = owed.saturating_sub(1);
    due
}

/// A container list that came too soon, with when it may be stored. The newest
/// is kept, at the time the first one set: Ghostship takes a list it sent as
/// known, and sends an unchanged one again only after 300 s.
type HeldList = Option<(tokio::time::Instant, FromGhostship)>;

/// Holds `message` back where it wasn't `taken`; a taken list is newer than
/// any held one, which goes.
fn hold_list(held: &mut HeldList, taken: bool, message: &FromGhostship) {
    let due = held.take().map_or_else(
        || tokio::time::Instant::now() + Duration::from_secs(CONTAINERS_EVERY),
        |(due, _)| due,
    );
    if !taken {
        *held = Some((due, message.clone()));
    }
}

/// A held list goes once the host no longer allows containers: stored after
/// that, it would bring back the list the new allow list made forgotten.
fn drop_unallowed_list(held: &mut HeldList, containers_allowed: bool) {
    if !containers_allowed {
        *held = None;
    }
}

/// Open, proven sessions (a few more than machines, for reconnects).
pub const SESSIONS_AT_ONCE: usize = 64;
/// The fewest seconds between two stored readings per machine, and between
/// two container lists per connection: more often is dropped.
pub(super) const READINGS_EVERY: u64 = 10;
pub(super) const CONTAINERS_EVERY: u64 = 5;
/// The most early container lists a connection is owed at once.
const LISTS_OWED: u8 = 8;
/// Seconds between two update reports, or two registry lists, kept from
/// one machine.
pub(super) const SHORT_LISTS_EVERY: u64 = 3;
/// The least time between two device lists kept from one machine, seconds.
pub(super) const DEVICES_EVERY: u64 = 240;
/// Changed allow lists stored per minute per connection.
pub(super) const ALLOWED_PER_MINUTE: usize = 6;
/// System service reports accepted in 30 seconds from one connection.
pub(super) const UNITS_PER_30_SECONDS: usize = 5;
/// Update outcomes kept a minute from one machine, at most.
pub(super) const UPDATES_PER_MINUTE: usize = 6;
/// Wrong authenticator codes refused lately, by machine (Ghostship's own
/// limit is five in 15 minutes).
pub(super) static WRONG_CODES: std::sync::LazyLock<Mutex<HashMap<String, Vec<Instant>>>> =
    std::sync::LazyLock::new(Mutex::default);
pub(super) const WRONG_CODES_LIMIT: usize = 5;
pub(super) const WRONG_CODES_A_DAY: usize = 10;

/// How long after asking for an update its outcome is accepted: longer than
/// the longest one (15 minutes to download, 10 for a slow start, and
/// stopping, starting and putting back).
pub(super) const UPDATE_ANSWER_SECONDS: u64 = 35 * 60;

/// Updates Bottleship asked for and hasn't heard the end of, by machine and
/// container; and when each machine's outcomes were stored (kept across
/// reconnections, so reconnecting doesn't reset the limit).
pub(super) struct UpdatesAsked {
    /// One time per update asked for and not yet heard the end of.
    asked: HashMap<(String, String), Vec<Instant>>,
    stored: HashMap<String, Vec<Instant>>,
}

pub(super) static UPDATES_ASKED: std::sync::LazyLock<Mutex<UpdatesAsked>> =
    std::sync::LazyLock::new(|| {
        Mutex::new(UpdatesAsked {
            asked: HashMap::new(),
            stored: HashMap::new(),
        })
    });

pub(super) fn updates_asked() -> std::sync::MutexGuard<'static, UpdatesAsked> {
    UPDATES_ASKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Bulk runs waiting for an update's outcome (C2 task 13), by machine and
/// container: told the outcome and Ghostship's words once it is accepted.
struct UpdateWaiter {
    /// The request's id, which a newer Ghostship says back.
    request: u64,
    /// The number of the connection it was asked on.
    connection: u64,
    told: tokio::sync::oneshot::Sender<(ghostship_proto::UpdateOutcome, String)>,
}
#[allow(clippy::type_complexity)]
static UPDATE_WAITERS: std::sync::LazyLock<Mutex<HashMap<(String, String), Vec<UpdateWaiter>>>> =
    std::sync::LazyLock::new(Mutex::default);

fn update_waiters() -> std::sync::MutexGuard<'static, HashMap<(String, String), Vec<UpdateWaiter>>>
{
    UPDATE_WAITERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// An update's place in line for its outcome.
pub struct Outcome(tokio::sync::oneshot::Receiver<(ghostship_proto::UpdateOutcome, String)>);

/// Waits in line for an update's outcome; called before the request is sent.
pub(super) fn await_update(
    machine: &str,
    container: &str,
    request: u64,
    connection: u64,
) -> Outcome {
    let (told, outcome) = tokio::sync::oneshot::channel();
    update_waiters()
        .entry((machine.to_string(), container.to_string()))
        .or_default()
        .push(UpdateWaiter {
            request,
            connection,
            told,
        });
    Outcome(outcome)
}

/// What came of an update: `answer` says whether it started.
async fn outcome_of(answer: Answer, outcome: Outcome) -> (Answer, bool) {
    if !matches!(answer, Answer::Done(_)) {
        // No outcome will follow: the receiver goes, so its sender is
        // dropped at the next outcome.
        return (answer, false);
    }
    match tokio::time::timeout(Duration::from_secs(UPDATE_ANSWER_SECONDS), outcome.0).await {
        Ok(Ok((outcome, message))) => answered(outcome, message),
        _ => (Answer::NoAnswer, false),
    }
}

/// A host's result as an answer, and whether a person has to look: the update
/// broke, or how it ended isn't known.
pub(crate) fn answered(outcome: ghostship_proto::UpdateOutcome, message: String) -> (Answer, bool) {
    use ghostship_proto::UpdateOutcome;
    match outcome {
        UpdateOutcome::Updated | UpdateOutcome::UpToDate => (Answer::Done(message), false),
        UpdateOutcome::Broken => (Answer::Refused(message), true),
        _ => (Answer::Refused(message), false),
    }
}

/// The most of a host's answer that is kept: enough for a whole refusal from
/// systemd or an engine, which a page folds away (#684).
const MAX_SAID: usize = 1000;

/// An accepted outcome goes to whoever waits for it: the one that asked
/// `request`. An older Ghostship says no id: the oldest waiter then, and for
/// one from a summary of time away (`away_on`, its connection's number) only
/// one asked before that connection.
pub(super) fn update_finished(
    machine: &str,
    container: &str,
    request: Option<u64>,
    away_on: Option<u64>,
    outcome: ghostship_proto::UpdateOutcome,
    message: &str,
) {
    let mut waiters = update_waiters();
    // Those who stopped waiting are dropped on the way.
    waiters.retain(|_, list| {
        list.retain(|waiter| !waiter.told.is_closed());
        !list.is_empty()
    });
    let key = (machine.to_string(), container.to_string());
    if let Some(list) = waiters.get_mut(&key) {
        let theirs = list.iter().position(|waiter| match request {
            Some(request) => waiter.request == request,
            None => away_on.is_none_or(|on| waiter.connection < on),
        });
        if let Some(at) = theirs {
            let waiter = list.remove(at);
            let _ = waiter.told.send((
                outcome,
                words::redact(message).chars().take(MAX_SAID).collect(),
            ));
        }
        if list.is_empty() {
            waiters.remove(&key);
        }
    }
}

/// Notes that an update was asked for (its outcome will be accepted).
pub(super) fn expect_update(machine: &str, container: &str) {
    let mut updates = updates_asked();
    let fresh = |at: &Instant| at.elapsed() < Duration::from_secs(UPDATE_ANSWER_SECONDS);
    updates.asked.retain(|_, times| {
        times.retain(fresh);
        !times.is_empty()
    });
    updates
        .asked
        .entry((machine.to_string(), container.to_string()))
        .or_default()
        .push(Instant::now());
}

/// That request was refused: its expectation goes (others for the same
/// container stay).
pub(super) fn forget_update(machine: &str, container: &str) {
    let mut updates = updates_asked();
    let key = (machine.to_string(), container.to_string());
    if let Some(times) = updates.asked.get_mut(&key) {
        times.pop();
        if times.is_empty() {
            updates.asked.remove(&key);
        }
    }
}

/// Whether an update outcome may be stored: Bottleship asked for that
/// update lately (each outcome once), and the machine is within its limit.
pub(super) fn take_update(machine: &str, container: &str) -> bool {
    if !words::container_name_ok(container) {
        return false;
    }
    let mut updates = updates_asked();
    let key = (machine.to_string(), container.to_string());
    let expected = updates.asked.get(&key).is_some_and(|times| {
        times
            .iter()
            .any(|at| at.elapsed() < Duration::from_secs(UPDATE_ANSWER_SECONDS))
    });
    if !expected {
        return false;
    }
    let stored = updates.stored.entry(machine.to_string()).or_default();
    stored.retain(|at| at.elapsed() < Duration::from_secs(60));
    if stored.len() >= UPDATES_PER_MINUTE {
        return false;
    }
    stored.push(Instant::now());
    if let Some(times) = updates.asked.get_mut(&key) {
        // The oldest still-current request is the one answered.
        times.retain(|at| at.elapsed() < Duration::from_secs(UPDATE_ANSWER_SECONDS));
        if !times.is_empty() {
            times.remove(0);
        }
        if times.is_empty() {
            updates.asked.remove(&key);
        }
    }
    true
}

pub(super) type Gate = std::sync::Arc<tokio::sync::Semaphore>;
pub(super) static HANDSHAKES: std::sync::LazyLock<Gate> =
    std::sync::LazyLock::new(|| Gate::new(tokio::sync::Semaphore::new(HANDSHAKES_AT_ONCE)));
pub(super) static OUTSIDE: std::sync::LazyLock<Gate> =
    std::sync::LazyLock::new(|| Gate::new(tokio::sync::Semaphore::new(OUTSIDE_AT_ONCE)));
pub(super) static SESSIONS: std::sync::LazyLock<Gate> =
    std::sync::LazyLock::new(|| Gate::new(tokio::sync::Semaphore::new(SESSIONS_AT_ONCE)));
pub(super) static BY_ADDRESS: std::sync::LazyLock<Mutex<HashMap<String, usize>>> =
    std::sync::LazyLock::new(Mutex::default);

/// One place for a handshake: given back when dropped.
pub struct HandshakePlace {
    _all: tokio::sync::OwnedSemaphorePermit,
    _outside: Option<tokio::sync::OwnedSemaphorePermit>,
    address: String,
}

impl std::fmt::Debug for HandshakePlace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HandshakePlace").finish_non_exhaustive()
    }
}

impl Drop for HandshakePlace {
    fn drop(&mut self) {
        let mut counts = BY_ADDRESS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(count) = counts.get_mut(&self.address) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                counts.remove(&self.address);
            }
        }
    }
}

/// A place for a handshake from `from`, or `None`: at most
/// [`PER_ADDRESS`] for one address, [`OUTSIDE_AT_ONCE`] for everyone outside
/// the home network together (so strangers can't crowd out the owner's own
/// machines), [`HANDSHAKES_AT_ONCE`] in all.
pub fn handshake_place(from: std::net::IpAddr, at_home: bool) -> Option<HandshakePlace> {
    let address = crate::auth::counted_address(from);
    {
        let mut counts = BY_ADDRESS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = counts.entry(address.clone()).or_insert(0);
        if *count >= PER_ADDRESS {
            return None;
        }
        *count += 1;
    }
    // From here, dropping `place` gives the address's count back.
    let give_back = |address: String| {
        let mut counts = BY_ADDRESS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(count) = counts.get_mut(&address) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                counts.remove(&address);
            }
        }
    };
    let outside = if at_home {
        None
    } else {
        match Gate::clone(&OUTSIDE).try_acquire_owned() {
            Ok(permit) => Some(permit),
            Err(_) => {
                give_back(address);
                return None;
            }
        }
    };
    match Gate::clone(&HANDSHAKES).try_acquire_owned() {
        Ok(all) => Some(HandshakePlace {
            _all: all,
            _outside: outside,
            address,
        }),
        Err(_) => {
            give_back(address);
            None
        }
    }
}

/// Whether a handshake from `from` would get a place now (for answering
/// "try later" before the upgrade; the place itself is taken after it).
pub fn handshake_place_free(from: std::net::IpAddr, at_home: bool) -> bool {
    let address = crate::auth::counted_address(from);
    let used = BY_ADDRESS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&address)
        .copied()
        .unwrap_or(0);
    used < PER_ADDRESS
        && HANDSHAKES.available_permits() > 0
        && (at_home || OUTSIDE.available_permits() > 0)
}

/// Sends one message within [`SEND_SECONDS`]. False if it couldn't.
pub(super) async fn send_within(socket: &mut WebSocket, message: Message) -> bool {
    matches!(
        tokio::time::timeout(Duration::from_secs(SEND_SECONDS), socket.send(message)).await,
        Ok(Ok(()))
    )
}

/// The next binary message (no time limit of its own: the callers' do).
pub(super) async fn next_binary(socket: &mut WebSocket) -> Option<Vec<u8>> {
    while let Some(Ok(message)) = socket.recv().await {
        match message {
            Message::Binary(bytes) => return Some(bytes.to_vec()),
            Message::Close(_) => return None,
            _ => {}
        }
    }
    None
}

/// Says why, and closes (each within the send time).
pub(super) async fn refuse(socket: &mut WebSocket, why: &str) {
    if send_within(socket, Message::Text(why.to_string().into())).await {
        send_within(socket, Message::Close(None)).await;
    }
}

/// `/ghostship/pair`: Ghostship's code against the waiting ones. Everything,
/// sending included, within [`HANDSHAKE_SECONDS`].
pub async fn serve_pairing(
    mut socket: WebSocket,
    db: Db,
    keys: Keypair,
    from: std::net::IpAddr,
    at_home: bool,
) {
    let Some(_place) = handshake_place(from, at_home) else {
        return;
    };
    let _ = tokio::time::timeout(
        Duration::from_secs(HANDSHAKE_SECONDS),
        pairing(&mut socket, db, keys, from),
    )
    .await;
}

pub(super) async fn pairing(socket: &mut WebSocket, db: Db, keys: Keypair, from: std::net::IpAddr) {
    let Some(first) = next_binary(socket).await else {
        return;
    };
    let Ok(hello) = ghostship_proto::pair_hello(&first) else {
        return refuse(socket, words::PAIR_REFUSED).await;
    };
    let now = crate::web::now();
    let code_id = hello.code_id.clone();
    let waiting = db
        .read(move |db| waiting_code(db, &code_id, now))
        .await
        .ok()
        .flatten();
    let Some((machine, psk)) = waiting else {
        return refuse(socket, words::PAIR_REFUSED).await;
    };
    let address = crate::auth::counted_address(from);
    let may_try = address_may_try(
        &mut WRONG_FROM
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        &hello.code_id,
        &address,
        Instant::now(),
    );
    // Counted only for a code that is waiting, so junk from strangers can't
    // use up the owner's pairing attempts.
    if !may_try || !pairing_allowed() {
        return refuse(socket, words::PAIR_TOO_MANY).await;
    }
    let answer = BottleshipIntro {
        public_key: keys.public.to_vec(),
        machine: machine.clone(),
    };
    match ghostship_proto::pair_answer(&psk, &hello, &answer) {
        Ok((intro, reply)) => {
            let (code_id, id) = (hello.code_id.clone(), machine.clone());
            let saved = db
                .call(move |db| paired(db, &code_id, &id, &intro, now, Some(from)))
                .await;
            if !matches!(saved, Ok(true)) {
                return refuse(socket, words::PAIR_REFUSED).await;
            }
            // A connection on the machine's old key ends now (and any still
            // in its handshake can't store anything: its key no longer
            // matches).
            Hub::new(db.clone()).drop_connection(&machine);
            if send_within(socket, Message::Binary(reply.into())).await {
                send_within(socket, Message::Close(None)).await;
            }
        }
        Err(_) => {
            note_wrong_from(
                &mut WRONG_FROM
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
                &hello.code_id,
                &address,
                Instant::now(),
            );
            let code_id = hello.code_id.clone();
            let _ = db.call(move |db| wrong_try(db, &code_id)).await;
            refuse(socket, words::PAIR_REFUSED).await;
        }
    }
}

/// Keeps what a Ghostship sent. False if its machine no longer exists with
/// the key this connection proved.
pub(super) async fn store(
    db: &Db,
    machine: &str,
    key: [u8; KEY_LEN],
    message: FromGhostship,
) -> Option<bool> {
    let now = crate::web::now();
    let id = machine.to_string();
    let stored = db
        .call(move |db| match &message {
            FromGhostship::Hello { .. } => hello(db, &id, &key, &message, now),
            FromGhostship::Stats(stats) => record_stats(db, &id, &key, stats, now),
            FromGhostship::Containers {
                containers,
                problem,
                ..
            } => match problem {
                // It couldn't read them: the last good list stays, and says why.
                Some(why) => record_container_problem(db, &id, &key, why, now),
                None => record_containers(db, &id, &key, containers, now),
            },
            FromGhostship::Allowed {
                allowed,
                unlocked_until,
                ..
            } => record_allowed(db, &id, &key, allowed, *unlocked_until, now),
            FromGhostship::Updated {
                container,
                outcome,
                message,
                keeps_mark,
                request,
            } => record_update(
                db,
                &id,
                &key,
                &ghostship_proto::AwayUpdate {
                    container: container.clone(),
                    outcome: *outcome,
                    message: message.clone(),
                    request: *request,
                },
                *keeps_mark,
                now,
            ),
            FromGhostship::Away(summary) => record_away(db, &id, &key, summary, now),
            FromGhostship::Devices { devices, .. } => record_devices(db, &id, &key, devices, now),
            FromGhostship::Security(report) => record_security(db, &id, &key, report, now),
            // C6: container alert rules matched on the machine.
            FromGhostship::LogMatches { matches } => seen(db, &id, &key, now).and_then(|ok| {
                if ok {
                    alert_rules::record_logs(db, &id, matches, now)?;
                }
                Ok(ok)
            }),
            FromGhostship::EventMatches { matches } => seen(db, &id, &key, now).and_then(|ok| {
                if ok {
                    alert_rules::record_events(db, &id, matches, now)?;
                }
                Ok(ok)
            }),
            FromGhostship::MetricMatches { matches } => seen(db, &id, &key, now).and_then(|ok| {
                if ok {
                    alert_rules::record_metrics(db, &id, matches, now)?;
                }
                Ok(ok)
            }),
            FromGhostship::Forgotten
            | FromGhostship::UpdateProgress(_)
            | FromGhostship::SelfUpdateStatus(_)
            | FromGhostship::SelfUpdateAnswer { .. }
            | FromGhostship::SelfUpdateDone(_)
            | FromGhostship::Result { .. }
            | FromGhostship::LogLines { .. }
            | FromGhostship::Inventory(_)
            | FromGhostship::HostWatch(_)
            | FromGhostship::Services(_)
            | FromGhostship::Units { .. }
            | FromGhostship::Lldp(_)
            | FromGhostship::Vms(_)
            | FromGhostship::Snmp(_)
            | FromGhostship::SnmpCounters(_)
            | FromGhostship::Scan(_)
            // C1 and C5 answers: read by the hub when they are asked for
            // (containers plans, task 5), never stored here.
            | FromGhostship::Inspected { .. }
            | FromGhostship::RawInspected { .. }
            | FromGhostship::Processes { .. }
            | FromGhostship::Revealed { .. }
            | FromGhostship::ContainerStats { .. }
            | FromGhostship::HostLive { .. }
            | FromGhostship::System { .. }
            | FromGhostship::Storage(_)
            | FromGhostship::Pruned { .. }
            | FromGhostship::LogsPage(_)
            | FromGhostship::Pods { .. }
            // C3: read by the hub when asked for; file text never stored.
            | FromGhostship::Stacks(_)
            | FromGhostship::StackFiles(_)
            | FromGhostship::StackDone(_)
            | FromGhostship::EngineInfo { .. }
            | FromGhostship::OwnFile { .. }
            | FromGhostship::Events { .. }
            | FromGhostship::Images { .. }
            | FromGhostship::AppFiles { .. }
            | FromGhostship::ImportFiles { .. }
            | FromGhostship::Templates { .. }
            // C5 Task 8: relayed to the console's browser, never stored.
            | FromGhostship::TerminalOutput(_)
            | FromGhostship::TerminalClosed(_) => seen(db, &id, &key, now),
            // C2: kept only for a machine whose key matches.
            FromGhostship::UpdateReport(report) => seen(db, &id, &key, now).and_then(|ok| {
                if ok {
                    super::updates::store(db, &id, report, now)?;
                }
                Ok(ok)
            }),
            FromGhostship::Registries { at, logins } => seen(db, &id, &key, now).inspect(|ok| {
                if *ok {
                    super::registries::keep(&id, (*at).min(now), logins);
                }
            }),
        })
        .await;
    match stored {
        Ok(exists) => Some(exists),
        Err(error) => {
            eprintln!("A machine's readings couldn't be kept: {error}");
            None
        }
    }
}

/// The handshake and the proof: which machine, its proven key, the open
/// channel, and its Hello. `None` if anything failed (it said why if it
/// could).
pub(super) async fn session_handshake(
    socket: &mut WebSocket,
    db: &Db,
    keys: &Keypair,
) -> Option<(
    String,
    [u8; KEY_LEN],
    ghostship_proto::Channel,
    FromGhostship,
)> {
    let first = next_binary(socket).await?;
    let Ok(greeting) = ghostship_proto::session_hello(&first) else {
        refuse(socket, words::SESSION_REFUSED).await;
        return None;
    };
    let machine = greeting.machine.clone();
    let lookup = machine.clone();
    let Some(key) = db.read(move |db| key_of(db, &lookup)).await.ok().flatten() else {
        refuse(socket, words::SESSION_UNKNOWN).await;
        return None;
    };
    let Ok((mut channel, reply)) = ghostship_proto::session_answer(&greeting, keys, &key) else {
        refuse(socket, words::SESSION_REFUSED).await;
        return None;
    };
    if !send_within(socket, Message::Binary(reply.into())).await {
        return None;
    }
    // The proof: its Hello, sealed with this connection's keys, which a
    // recording of an earlier handshake can never make.
    let proof = next_binary(socket).await?;
    match channel.open::<FromGhostship>(&proof) {
        Ok(hello @ FromGhostship::Hello { .. }) => Some((machine, key, channel, hello)),
        _ => None,
    }
}

/// `/ghostship/connect`: a paired Ghostship proves who it is, then stays
/// connected, sending readings and taking requests.
///
/// It counts as connected only once its first message after the handshake
/// (its Hello) has arrived and passed its check: that message depends on
/// Bottleship's fresh key for this connection, so a recording of an earlier
/// handshake can never pass, and never pushes the real Ghostship aside.
/// Everything until then, sending included, happens within
/// [`HANDSHAKE_SECONDS`]; afterwards every message must leave within
/// [`SEND_SECONDS`].
pub async fn serve_session(
    mut socket: WebSocket,
    db: Db,
    keys: Keypair,
    from: std::net::IpAddr,
    at_home: bool,
    sealer: crate::auth::GitSealer,
) {
    let Some(place) = handshake_place(from, at_home) else {
        return;
    };
    // One deadline for everything until the session starts, the "busy"
    // refusal included.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(HANDSHAKE_SECONDS);
    let proven = tokio::time::timeout_at(deadline, session_handshake(&mut socket, &db, &keys))
        .await
        .ok()
        .flatten();
    let Some((machine, key, mut channel, greeting)) = proven else {
        return;
    };
    // Step 51: inventory requests only to a Ghostship that understands them.
    let mut inventory_session = inventory::Session::new(&greeting);
    // C3: stacks asked with the inventory, only of a Ghostship listing
    // `stacks` on a machine allowing `containers`.
    let mut stacks_session = crate::stacks::session::Session::default();
    let mut pages = super::asks::Pages::default();
    // Step 50: Suricata's messages only from a Ghostship told this
    // Bottleship knows them.
    // Switched off in Optional features (#301): Ghostship is not told, so it
    // sends none.
    let security = match crate::features::Features::load(&db).await {
        Ok(on) if on.security => security_wanted(&greeting, crate::web::now()),
        _ => None,
    };
    // Step 51c: host watch only for a Ghostship that understands it, on a
    // host that allows it.
    let mut watches_host = hostwatch::wanted(&greeting);
    // Step 52: device names only from a Ghostship that says it sends them.
    let wants_names = names_understood(&greeting);
    // Step 52: the service check and wake, only for a Ghostship that knows them.
    let features = |word: &str| matches!(&greeting, FromGhostship::Hello { features, .. } if features.iter().take(crate::machines::MAX_FEATURES).any(|w| w == word));
    let knows_services = features(ghostship_proto::services::FEATURE_SERVICES);
    let mut checks_services = knows_services
        && matches!(&greeting, FromGhostship::Hello { allowed, .. } if allowed.iter().take(crate::machines::MAX_WORDS).any(|w| w == "services"));
    let knows_host_watch = features(ghostship_proto::inventory::FEATURE_HOSTWATCH);
    let wakes = features(ghostship_proto::services::FEATURE_WAKE);
    keep_code_ready(&db, &machine, None);
    keep_by_code(&db, &machine, None);
    super::own_update_run::keep_status(&db, &machine, None);
    super::own_update_run::came_back(&db, &machine).await;
    let mut last_outcome: Option<(u64, Instant)> = None;
    {
        let mut known = PASSKEYS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let place = (db.data_dir().to_path_buf(), machine.clone());
        if features(ghostship_proto::passkey::FEATURE_PASSKEY) {
            known.insert(place, HostPasskeys::default());
        } else {
            known.remove(&place);
        }
    }
    // C1 and C5: the features listed, kept for the requests sent later.
    let listed: Vec<String> = match &greeting {
        FromGhostship::Hello { features, .. } => features
            .iter()
            .take(crate::machines::MAX_FEATURES)
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    // Scanopy ports: device kinds and SSH lines once asked for; lldpd only
    // with the host's own `lldp`.
    let wants_kinds = features(ghostship_proto::kinds::FEATURE_KINDS);
    let wants_greetings = knows_services && features(ghostship_proto::services::FEATURE_GREETINGS);
    let wants_identified = knows_services && features(ghostship_proto::services::FEATURE_IDENTIFY);
    let wants_certs = knows_services && features(ghostship_proto::services::FEATURE_CERTS);
    let knows_lldp = features(ghostship_proto::lldp::FEATURE_LLDP);
    let mut reads_lldp = knows_lldp
        && matches!(&greeting, FromGhostship::Hello { allowed, .. } if allowed.iter().take(crate::machines::MAX_WORDS).any(|w| w == "lldp"));
    let mut lldp_asked: Option<u64> = None;
    let mut last_lldp: Option<Instant> = None;
    // S4: the virtual machines of a libvirt host, only with the host's own `vms`.
    let knows_vms = features(ghostship_proto::vms::FEATURE_VMS);
    let mut lists_vms = knows_vms
        && matches!(&greeting, FromGhostship::Hello { allowed, .. } if allowed.iter().take(crate::machines::MAX_WORDS).any(|w| w == "vms"));
    let mut vms_asked: Option<u64> = None;
    let mut last_vms: Option<Instant> = None;
    // P3 Scan: the sweeps' runs and "Scan now", only with the host's own `sweep`.
    let knows_scans = features(ghostship_proto::scan::FEATURE_SCAN);
    let mut lists_scans = knows_scans
        && matches!(&greeting, FromGhostship::Hello { allowed, .. } if allowed.iter().take(crate::machines::MAX_WORDS).any(|w| w == "sweep"));
    // The last few asks, so a "Scan now" answer isn't lost to a state ask sent after it.
    let mut scan_asked: std::collections::VecDeque<u64> = std::collections::VecDeque::new();
    // S2: the switches the host named, read over SNMP; only with the host's
    // own `snmp`.
    let knows_snmp = features(ghostship_proto::snmp::FEATURE_SNMP);
    let mut reads_snmp = knows_snmp
        && matches!(&greeting, FromGhostship::Hello { allowed, .. } if allowed.iter().take(crate::machines::MAX_WORDS).any(|w| w == "snmp"));
    let mut snmp_asked: Option<u64> = None;
    // The bytes the switches counted on each port, only while the map shows
    // traffic and only of a Ghostship that knows the ask.
    let knows_counters = features(ghostship_proto::snmp::FEATURE_SNMP_COUNTERS);
    let mut counters_asked: Option<u64> = None;
    let mut last_snmp: Option<Instant> = None;
    let applies_rules = features(ghostship_proto::alerts::FEATURE_ALERT_RULES);
    let reads_stacks = features(ghostship_proto::stacks::FEATURE_STACKS)
        && matches!(&greeting, FromGhostship::Hello { allowed, .. } if allowed.iter().take(crate::machines::MAX_WORDS).any(|w| w == "containers"));
    // Step 49d-2: system services, only for a Ghostship that lists them.
    let reads_units = units::understood(&greeting);
    // Reports are every 30 seconds, plus one after each action: a few in
    // that time are fine, a flood is not.
    let mut units_times: Vec<Instant> = Vec::new();
    let mut services_asked: Option<u64> = None;
    let mut last_services: Option<Instant> = None;
    let mut last_host_watch: Option<Instant> = None;
    let mut host_watch_asked: Option<u64> = None;
    let Ok(_session) = Gate::clone(&SESSIONS).try_acquire_owned() else {
        let _ = tokio::time::timeout_at(deadline, refuse(&mut socket, words::SESSION_BUSY)).await;
        return;
    };
    drop(place);
    // Its key must still be the machine's (checked in the database), or it
    // doesn't count as connected; a database problem counts as no.
    if store(&db, &machine, key, greeting).await != Some(true) {
        return;
    }
    // Bottleship's time first: Ghostship measures freshness against it.
    let Ok(sealed) = channel.seal(&ToGhostship::Ping(Ping {
        at: crate::web::now(),
    })) else {
        return;
    };
    if !send_within(&mut socket, Message::Binary(sealed.into())).await {
        return;
    }
    // Before anything that brings a summary of time away, so its update
    // results can say which request each ends.
    if listed
        .iter()
        .any(|word| word == ghostship_proto::FEATURE_UPDATE_IDS)
    {
        let Ok(sealed) = channel.seal(&ToGhostship::UpdateIds(Ping {
            at: crate::web::now(),
        })) else {
            return;
        };
        if !send_within(&mut socket, Message::Binary(sealed.into())).await {
            return;
        }
    }
    if let Some(security) = security {
        let Ok(sealed) = channel.seal(&security) else {
            return;
        };
        if !send_within(&mut socket, Message::Binary(sealed.into())).await {
            return;
        }
    }
    // Once per session, and only to a Ghostship that lists the word (an
    // older one would drop the session on a message it doesn't know).
    if wants_names {
        let Ok(sealed) = channel.seal(&ToGhostship::NamesWanted(Ping {
            at: crate::web::now(),
        })) else {
            return;
        };
        if !send_within(&mut socket, Message::Binary(sealed.into())).await {
            return;
        }
    }
    if reads_units {
        let Ok(sealed) = channel.seal(&units::wanted(crate::web::now())) else {
            return;
        };
        if !send_within(&mut socket, Message::Binary(sealed.into())).await {
            return;
        }
    }
    for (wanted, message) in [
        (
            wants_kinds,
            ToGhostship::KindsWanted as fn(Ping) -> ToGhostship,
        ),
        (wants_greetings, ToGhostship::GreetingsWanted),
        (wants_identified, ToGhostship::IdentifyWanted),
        (wants_certs, ToGhostship::CertsWanted),
    ] {
        if !wanted {
            continue;
        }
        let Ok(sealed) = channel.seal(&message(Ping {
            at: crate::web::now(),
        })) else {
            return;
        };
        if !send_within(&mut socket, Message::Binary(sealed.into())).await {
            return;
        }
    }
    // C2: update reports and registry lists, once a session, only to a
    // Ghostship that lists the word.
    for (feature, message) in [
        (
            ghostship_proto::updates::FEATURE_UPDATE_CHECK,
            ToGhostship::UpdatesWanted as fn(Ping) -> ToGhostship,
        ),
        (
            ghostship_proto::registries::FEATURE_REGISTRIES,
            ToGhostship::RegistriesWanted,
        ),
        // #686: without this, Ghostship tells nothing of its updates.
        (
            ghostship_proto::progress::FEATURE_UPDATE_PROGRESS,
            ToGhostship::ProgressAsk,
        ),
        // After progress, so a run going on is told of from the start.
        (
            ghostship_proto::self_update::FEATURE_SELF_UPDATE,
            ToGhostship::SelfUpdateAsk,
        ),
    ] {
        if !listed.iter().any(|given| given == feature) {
            continue;
        }
        let Ok(sealed) = channel.seal(&message(Ping {
            at: crate::web::now(),
        })) else {
            return;
        };
        if !send_within(&mut socket, Message::Binary(sealed.into())).await {
            return;
        }
    }
    // C6: container alert rules, only to a Ghostship that lists them.
    {
        let place = (db.data_dir().to_path_buf(), machine.clone());
        let mut known = RULES_KNOWN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if applies_rules {
            known.insert(place);
        } else {
            known.remove(&place);
        }
    }
    if applies_rules {
        let (id, now) = (machine.clone(), crate::web::now());
        if let Ok(rules) = db
            .read(move |db| alert_rules::watch_rules_for(db, &id, now))
            .await
        {
            let Ok(sealed) = channel.seal(&ToGhostship::WatchRules(rules)) else {
                return;
            };
            if !send_within(&mut socket, Message::Binary(sealed.into())).await {
                return;
            }
        }
    }
    let hub = Hub::new(db.clone());
    let (number, mut requests) = hub.open(&machine);
    // Step 44f, on every connection. Machines that never watched are sent
    // nothing (an older Ghostship wouldn't know the message).
    let watching = {
        let (machine, sealer) = (machine.clone(), sealer.clone());
        db.read(move |db| {
            // The watcher gets its copy; one that was the watcher is told to
            // drop it (it may have been offline when it was replaced).
            // Only a Ghostship that allows "watch" knows the message (an
            // older one, or one re-paired, would drop the session).
            let allows = get(db, &machine)?
                .is_some_and(|found| found.allowed.iter().any(|word| word == "watch"));
            if allows && watch_known(db, &machine)? {
                watch_request(db, &sealer, &machine, crate::web::now()).map(Some)
            } else {
                Ok(None)
            }
        })
        .await
        .ok()
        .flatten()
    };
    if let Some(watch) = watching {
        hub.send(&machine, ToGhostship::Watch(watch));
    }
    let mut ping = tokio::time::interval(Duration::from_secs(PING_SECONDS));
    ping.tick().await;
    // The first inventory a few seconds in, then every 10 minutes.
    let mut host_watch_timer = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(15),
        Duration::from_secs(hostwatch::ASK_EVERY_SECONDS),
    );
    let mut services_timer = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(30),
        Duration::from_secs(crate::network::ports::ASK_EVERY_SECONDS),
    );
    let mut snmp_timer = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(45),
        Duration::from_secs(crate::network::switches::ASK_EVERY_SECONDS),
    );
    let mut counters_timer = tokio::time::interval(Duration::from_secs(
        crate::network::switches::COUNT_EVERY_SECONDS,
    ));
    counters_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The ports' speeds come with the counters: asked for now and then by
    // themselves too, while a place takes the alert for a slower link.
    let mut speeds_at = crate::web::now() - crate::network::speeds::ASK_EVERY + 60;
    let mut inventory_timer = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(5),
        Duration::from_secs(inventory::ASK_EVERY_SECONDS),
    );
    let mut heard = Instant::now();
    let (mut last_stats, mut last_containers): (Option<Instant>, Option<Instant>) = (None, None);
    let mut last_devices: Option<Instant> = None;
    // C2: an update report or a registry list comes once a session and
    // after Check now or a change; one every few seconds is plenty.
    let (mut last_updates, mut last_registries): (Option<Instant>, Option<Instant>) = (None, None);
    // C6: Ghostship sends each kind of match at most every two seconds (often two kinds
    // together); faster than once a second per kind is a flood.
    let mut last_matches: [Option<Instant>; 3] = [None; 3];
    let match_kind = |message: &FromGhostship| match message {
        FromGhostship::LogMatches { .. } => Some(0),
        FromGhostship::EventMatches { .. } => Some(1),
        FromGhostship::MetricMatches { .. } => Some(2),
        _ => None,
    };
    let mut last_allowed: Option<(Vec<String>, Option<i64>)> = None;
    let mut allowed_stores: Vec<Instant> = Vec::new();
    let mut pending_allowed: Option<FromGhostship> = None;
    // Lists an action or change asked from here may send ahead of its answer.
    let mut lists_owed: u8 = 0;
    let mut held_list: HeldList = None;
    let too_soon = |last: &Option<Instant>, every: u64| {
        last.is_some_and(|at| at.elapsed() < Duration::from_secs(every))
    };
    loop {
        tokio::select! {
            _ = ping.tick() => {
                if heard.elapsed() > Duration::from_secs(PING_SECONDS * 2) {
                    break;
                }
                // Still this machine's key? (A new pairing replaces it; this
                // catches a connection the new pairing couldn't drop.)
                let (id, now) = (machine.clone(), crate::web::now());
                if let Ok(false) = db.call(move |db| seen(db, &id, &key, now)).await {
                    break;
                }
                // An allow list held back by the limit, stored now.
                if let Some(held) = pending_allowed.take() {
                    if let FromGhostship::Allowed { allowed, unlocked_until, .. } = &held {
                        last_allowed = Some((allowed.clone(), *unlocked_until));
                    }
                    if store(&db, &machine, key, held).await == Some(false) {
                        break;
                    }
                }
                let Ok(sealed) = channel.seal(&ToGhostship::Ping(Ping { at: crate::web::now() })) else { break };
                if !send_within(&mut socket, Message::Binary(sealed.into())).await {
                    break;
                }
            }
            () = tokio::time::sleep_until(held_list.as_ref().map_or_else(tokio::time::Instant::now, |held| held.0)), if held_list.is_some() => {
                if let Some((_, held)) = held_list.take() {
                    last_containers = Some(Instant::now());
                    if store(&db, &machine, key, held).await == Some(false) {
                        break;
                    }
                }
            }
            _ = host_watch_timer.tick(), if watches_host => {
                let (id, request) = hostwatch::request(crate::web::now());
                host_watch_asked = Some(id);
                let Ok(sealed) = channel.seal(&request) else { break };
                if !send_within(&mut socket, Message::Binary(sealed.into())).await {
                    break;
                }
            }
            _ = services_timer.tick(), if checks_services => {
                let (id, request) = crate::network::ports::request(crate::web::now());
                services_asked = Some(id);
                let Ok(sealed) = channel.seal(&request) else { break };
                if !send_within(&mut socket, Message::Binary(sealed.into())).await {
                    break;
                }
            }
            _ = snmp_timer.tick(), if reads_snmp => {
                let (id, request) = crate::network::switches::request(crate::web::now());
                snmp_asked = Some(id);
                let Ok(sealed) = channel.seal(&request) else { break };
                if !send_within(&mut socket, Message::Binary(sealed.into())).await {
                    break;
                }
            }
            _ = counters_timer.tick(), if reads_snmp && knows_counters => {
                let now = crate::web::now();
                if !crate::network::switches::wanted(now) {
                    if now - speeds_at < crate::network::speeds::ASK_EVERY {
                        continue;
                    }
                    speeds_at = now;
                    let kind = crate::events::EventKind::LinkSlowed;
                    if !matches!(db.read(move |db| crate::alerts::wanted(db, kind)).await, Ok(true)) {
                        continue;
                    }
                }
                let (id, request) = crate::network::switches::counters_request(now);
                counters_asked = Some(id);
                let Ok(sealed) = channel.seal(&request) else { break };
                if !send_within(&mut socket, Message::Binary(sealed.into())).await {
                    break;
                }
            }
            _ = inventory_timer.tick() => {
                let request = inventory::request(crate::web::now());
                if inventory_session.admit(&request) {
                    let Ok(sealed) = channel.seal(&request) else { break };
                    if !send_within(&mut socket, Message::Binary(sealed.into())).await {
                        break;
                    }
                }
                let request = crate::stacks::session::request(crate::web::now());
                if reads_stacks && stacks_session.admit(&request) {
                    let Ok(sealed) = channel.seal(&request) else { break };
                    if !send_within(&mut socket, Message::Binary(sealed.into())).await {
                        break;
                    }
                }
            }
            request = requests.recv() => {
                let Some(request) = request else { break };
                // An inventory request from the map page: only when this
                // Ghostship understands it and none is being answered.
                if !inventory_session.admit(&request)
                    || (matches!(request, ToGhostship::HostWatch(_)) && !watches_host)
                    || (matches!(request, ToGhostship::ServicesAsk(_)) && !checks_services)
                    || (matches!(request, ToGhostship::LldpAsk(_)) && !reads_lldp)
                    || (matches!(request, ToGhostship::VmsAsk(_)) && !lists_vms)
                    || (matches!(request, ToGhostship::ScanAsk(_)) && !lists_scans)
                    || (matches!(request, ToGhostship::Wake(_)) && !wakes)
                    || (matches!(request, ToGhostship::UnitAction(_)) && !reads_units)
                    // C1 and C5: never to a Ghostship that didn't list the feature.
                    || super::asks::feature_for(&request).is_some_and(|word| !listed.iter().any(|given| given == word))
                {
                    continue;
                }
                // An ask from a page: its answer is the one taken.
                if let ToGhostship::ServicesAsk(ask) = &request {
                    services_asked = Some(ask.id);
                }
                if let ToGhostship::LldpAsk(ask) = &request {
                    lldp_asked = Some(ask.id);
                }
                if let ToGhostship::VmsAsk(ask) = &request {
                    vms_asked = Some(ask.id);
                }
                if let ToGhostship::ScanAsk(ask) = &request {
                    scan_asked.push_front(ask.id);
                    scan_asked.truncate(4);
                }
                if matches!(request, ToGhostship::Action(_) | ToGhostship::ContainerChange(_)) {
                    lists_owed = lists_owed.saturating_add(1).min(LISTS_OWED);
                }
                let forget = matches!(request, ToGhostship::Forget(_));
                let Ok(sealed) = channel.seal(&request) else { break };
                if !send_within(&mut socket, Message::Binary(sealed.into())).await || forget {
                    break;
                }
            }
            message = socket.recv() => {
                let bytes = match message {
                    Some(Ok(Message::Binary(bytes))) => bytes,
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => continue,
                };
                // A message that fails its check ends the connection.
                let Ok(message) = channel.open::<FromGhostship>(&bytes) else { break };
                heard = Instant::now();
                // Step 52: the service check's answer, only for the id asked.
                // Scanopy P5: where it is plugged in, only for the id asked.
                if let FromGhostship::Lldp(report) = message {
                    if !reads_lldp || lldp_asked != Some(report.id) || too_soon(&last_lldp, 60) {
                        continue;
                    }
                    lldp_asked = None;
                    last_lldp = Some(Instant::now());
                    let (id, now) = (machine.clone(), crate::web::now());
                    match db.call(move |db| crate::network::lldp::record(db, &id, &key, &report, now)).await {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(error) => eprintln!("A machine's switch port couldn't be kept: {error}"),
                    }
                    continue;
                }
                // S4: the virtual machines, only for the id asked.
                if let FromGhostship::Vms(report) = message {
                    if !lists_vms || vms_asked != Some(report.id) || too_soon(&last_vms, 60) {
                        continue;
                    }
                    vms_asked = None;
                    last_vms = Some(Instant::now());
                    let (id, now) = (machine.clone(), crate::web::now());
                    match db.call(move |db| crate::network::vms::record(db, &id, &key, &report, now)).await {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(error) => eprintln!("A machine's virtual machines couldn't be kept: {error}"),
                    }
                    continue;
                }
                // P3 Scan: the sweeps' runs, only for the id asked.
                if let FromGhostship::Scan(report) = message {
                    let Some(at) = scan_asked.iter().position(|id| *id == report.id) else {
                        continue;
                    };
                    if !lists_scans {
                        continue;
                    }
                    scan_asked.remove(at);
                    let (id, now) = (machine.clone(), crate::web::now());
                    match db.call(move |db| crate::network::scans::record(db, &id, &key, &report, now)).await {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(error) => eprintln!("A machine's scans couldn't be kept: {error}"),
                    }
                    continue;
                }
                // S2: the switches' ports, only for the id asked.
                if let FromGhostship::Snmp(report) = message {
                    if !reads_snmp || snmp_asked != Some(report.id) || too_soon(&last_snmp, 60) {
                        continue;
                    }
                    snmp_asked = None;
                    last_snmp = Some(Instant::now());
                    let (id, now) = (machine.clone(), crate::web::now());
                    match db.call(move |db| crate::network::switches::record(db, &id, &key, &report, now)).await {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(error) => eprintln!("A machine's switch ports couldn't be kept: {error}"),
                    }
                    continue;
                }
                // The switches' counters, only for the id asked; never kept.
                if let FromGhostship::SnmpCounters(report) = message {
                    if reads_snmp && knows_counters && counters_asked == Some(report.id) {
                        counters_asked = None;
                        let (id, now) = (machine.clone(), crate::web::now());
                        crate::network::switches::counted(&machine, &report, now);
                        if let Err(error) = db
                            .call(move |db| crate::network::speeds::note(db, &id, &report, now))
                            .await
                        {
                            eprintln!("A switch's port speeds couldn't be kept: {error}");
                        }
                    }
                    continue;
                }
                if let FromGhostship::Services(report) = message {
                    if !checks_services
                        || services_asked != Some(report.id)
                        || too_soon(&last_services, 60)
                    {
                        continue;
                    }
                    services_asked = None;
                    last_services = Some(Instant::now());
                    let (id, now) = (machine.clone(), crate::web::now());
                    match db.call(move |db| crate::network::ports::record(db, &id, &key, &report, now)).await {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(error) => eprintln!("A machine's service check couldn't be kept: {error}"),
                    }
                    continue;
                }
                // Step 49d-2: the named services' state, only after asking
                // for it (and only a Ghostship that lists it).
                if let FromGhostship::Units { units: reported, .. } = message {
                    units_times.retain(|at| at.elapsed() < Duration::from_secs(30));
                    if !reads_units || units_times.len() >= UNITS_PER_30_SECONDS {
                        continue;
                    }
                    units_times.push(Instant::now());
                    let (id, now) = (machine.clone(), crate::web::now());
                    match db.call(move |db| units::record(db, &id, &key, &reported, now)).await {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(error) => eprintln!("A machine's system services couldn't be kept: {error}"),
                    }
                    continue;
                }
                // Step 51c: a host watch report, at most one a minute.
                if let FromGhostship::HostWatch(report) = message {
                    // Only the answer to the request asked, once.
                    if !watches_host
                        || host_watch_asked != Some(report.id)
                        || too_soon(&last_host_watch, 60)
                        || !take_host_watch(&machine)
                    {
                        continue;
                    }
                    host_watch_asked = None;
                    last_host_watch = Some(Instant::now());
                    let (id, now) = (machine.clone(), crate::web::now());
                    match db.call(move |db| hostwatch::record(db, &id, &key, &report, now)).await {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(error) => eprintln!("A machine's host watch report couldn't be kept: {error}"),
                    }
                    continue;
                }
                // Step 51: inventory pages, put together here, stored once whole.
                if let FromGhostship::Inventory(page) = message {
                    if let Some(answer) = inventory_session.take(page, crate::web::now()) {
                        let id = machine.clone();
                        match db.call(move |db| inventory::store(db, &id, &key, answer)).await {
                            Ok(true) => {}
                            Ok(false) => break,
                            Err(error) => eprintln!("A machine's container map couldn't be kept: {error}"),
                        }
                    }
                    continue;
                }
                // C3: stacks pages, put together here, stored once whole
                // (names, units and hashes; never any file's text).
                if let FromGhostship::Stacks(page) = message {
                    if let Some(whole) = stacks_session.take(page) {
                        let (id, now) = (machine.clone(), crate::web::now());
                        if let Err(error) = db.call(move |db| crate::stacks::store::save(db, &id, &whole, now)).await {
                            eprintln!("A machine's stacks couldn't be kept: {error}");
                        }
                    }
                    continue;
                }
                // C1: storage and log search pages, put together per request
                // and handed over whole; only for a request this machine was
                // asked and is still waiting.
                let here = hub.place(&machine);
                let asked_here = |id: u64| {
                    WAITING
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .get(&id)
                        .is_some_and(|(place, _)| *place == here)
                };
                let deliver = |whole: Option<(u64, Reply)>| {
                    let Some((id, reply)) = whole else { return };
                    let tell = WAITING
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove(&id)
                        .map(|(_, tell)| tell);
                    if let Some(tell) = tell {
                        let _ = tell.send(reply);
                    }
                };
                if matches!(message, FromGhostship::Storage(_) | FromGhostship::LogsPage(_) | FromGhostship::StackFiles(_)) {
                    pages.keep_waiting(asked_here);
                }
                if let FromGhostship::Storage(page) = message {
                    if asked_here(page.id) {
                        deliver(pages.storage(page));
                    }
                    continue;
                }
                if let FromGhostship::LogsPage(page) = message {
                    if asked_here(page.id) {
                        deliver(pages.logs(page));
                    }
                    continue;
                }
                // #686: an update's progress is kept in memory, for the run
                // that asked for that update.
                if let FromGhostship::UpdateProgress(progress) = message {
                    super::progress::take(&machine, progress);
                    continue;
                }
                // "Update Ghostship": whether it can, and what the last one did.
                if let FromGhostship::SelfUpdateStatus(status) = message {
                    super::own_update_run::keep_status(&db, &machine, Some(status));
                    continue;
                }
                if let FromGhostship::SelfUpdateDone(outcome) = message {
                    // Said once a session: the same one again at once, or a
                    // stream of them, is dropped.
                    let run = outcome.run;
                    if last_outcome.is_some_and(|(last, at)| {
                        at.elapsed() < Duration::from_millis(if last == run { 5000 } else { 200 })
                    }) {
                        continue;
                    }
                    last_outcome = Some((run, Instant::now()));
                    match super::own_update_run::take_outcome(&db, &machine, outcome).await {
                        Ok(kept) => {
                            let Ok(sealed) = channel.seal(&kept) else { break };
                            if !send_within(&mut socket, Message::Binary(sealed.into())).await {
                                break;
                            }
                        }
                        // Not confirmed: the host says it again.
                        Err(error) => eprintln!("How a Ghostship's update ended couldn't be stored: {error}"),
                    }
                    continue;
                }
                // C3: a stack's files go to the admin who asked, never stored.
                if let FromGhostship::StackFiles(page) = message {
                    if asked_here(page.id) {
                        deliver(pages.stack_files(page));
                    }
                    continue;
                }
                // Readings too often are dropped; Hello came once already,
                // and "forgotten" only ever follows a Forget (which ends the
                // connection), so neither is kept here.
                // #683: a Ghostship older than the check says it only as it
                // refuses.
                if let FromGhostship::Result { ok: false, message: said, .. }
                | FromGhostship::Updated { message: said, .. } = &message
                    && words::short_reason(said).is_some()
                {
                    let id = machine.clone();
                    if let Err(error) = db.call(move |db| crate::machines::note_bus_blocked(db, &id)).await {
                        eprintln!("A machine's AppArmor refusal couldn't be noted: {error}");
                    }
                }
                // An answer goes to whoever is waiting for it (only answers
                // to this machine's own requests count).
                let reply = match &message {
                    FromGhostship::Result { id, ok, message: said } => Some((*id, Reply::Result(*ok, clean(said, MAX_SAID)))),
                    FromGhostship::LogLines { id, lines } => Some((
                        *id,
                        Reply::Lines(
                            lines
                                .iter()
                                .take(ghostship_proto::MAX_LOG_LINES as usize)
                                .map(|line| ghostship_proto::LogLine {
                                    at_ns: line.at_ns,
                                    error_stream: line.error_stream,
                                    text: words::hide_log(&clean_log_line(&line.text))
                                        .chars()
                                        .take(ghostship_proto::MAX_LOG_LINE)
                                        .collect(),
                                })
                                .collect(),
                        ),
                    )),
                    FromGhostship::Inspected { id, details } => {
                        Some((*id, Reply::Details(Box::new(super::asks::cleaned((**details).clone())))))
                    }
                    FromGhostship::Revealed { id, value } => Some((
                        *id,
                        Reply::Revealed(Revealed(
                            value.chars().take(ghostship_proto::reveal::MAX_REVEALED).collect(),
                        )),
                    )),
                    FromGhostship::Processes { id, list } => Some((
                        *id,
                        Reply::Processes(ghostship_proto::processes::clean(&list.titles, &list.rows)),
                    )),
                    FromGhostship::RawInspected { id, json, cut } => {
                        // Hidden on the machine; hidden again here, and
                        // nothing that isn't JSON is shown.
                        let tree = serde_json::from_str::<serde_json::Value>(json).ok().map(|mut tree| {
                            ghostship_proto::raw_inspect::hide_tree(&mut tree, "", &[]);
                            tree
                        });
                        match tree {
                            Some(tree) => Some((*id, Reply::Raw(Box::new(tree), *cut))),
                            None => Some((*id, Reply::Result(false, "the answer wasn't JSON".to_string()))),
                        }
                    }
                    FromGhostship::ContainerStats { id, live } => Some((*id, Reply::Live(live.clone()))),
                    FromGhostship::System { id, part } => Some((
                        *id,
                        Reply::System(Box::new(ghostship_proto::system::clean(part))),
                    )),
                    FromGhostship::HostLive { id, live } => Some((*id, Reply::HostLive(Box::new(live.clone())))),
                    FromGhostship::Templates { id, done } => {
                        use ghostship_proto::custom_templates::{TemplatesDone, clean};
                        let done = match done {
                            TemplatesDone::Listed(listed) => TemplatesDone::Listed(clean(listed)),
                            TemplatesDone::Text(text) => TemplatesDone::Text(text.clone()),
                        };
                        Some((*id, Reply::Templates(done)))
                    }
                    FromGhostship::Images { id, done } => {
                        let done = match done {
                            ghostship_proto::images::ImagesDone::Found(hits) => {
                                ghostship_proto::images::ImagesDone::Found(
                                    ghostship_proto::images::clean_hits(hits),
                                )
                            }
                            other => other.clone(),
                        };
                        Some((*id, Reply::Images(done)))
                    }
                    FromGhostship::AppFiles { id, done } => {
                        Some((*id, Reply::AppFiles(done.clone())))
                    }
                    FromGhostship::ImportFiles { id, done } => {
                        Some((*id, Reply::ImportFiles(done.clone())))
                    }
                    FromGhostship::Events { id, events, cut } => {
                        let (kept, also_cut) = ghostship_proto::events::clean(events);
                        Some((*id, Reply::Events(kept, *cut || also_cut)))
                    }
                    FromGhostship::OwnFile { id, file } => Some((
                        *id,
                        Reply::OwnFile(Box::new(ghostship_proto::own_file::clean(file))),
                    )),
                    FromGhostship::EngineInfo { id, info } => Some((
                        *id,
                        Reply::EngineInfo(Box::new(ghostship_proto::engine_info::clean(info))),
                    )),
                    FromGhostship::Pruned { id, removed, kept, freed } => Some((
                        *id,
                        Reply::Pruned(super::asks::cleaned_pruned(removed, kept, *freed)),
                    )),
                    FromGhostship::Pods { id, pods } => Some((*id, Reply::Pods(super::asks::cleaned_pods(pods)))),
                    FromGhostship::SelfUpdateAnswer { id, refused } => Some((*id, Reply::OwnUpdate(*refused))),
                    FromGhostship::StackDone(done) => Some((done.id, Reply::StackDone(Box::new(super::asks::cleaned_done(done))))),
                    _ => None,
                };
                if let Some((id, reply)) = reply {
                    let id = &id;
                    let mut waiting = WAITING
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let ours = waiting
                        .get(id)
                        .is_some_and(|(place, _)| *place == hub.place(&machine));
                    let tell = if ours { waiting.remove(id).map(|(_, tell)| tell) } else { None };
                    drop(waiting);
                    if let Some(tell) = tell {
                        let _ = tell.send(reply);
                    }
                    continue;
                }
                let keep = match &message {
                    FromGhostship::Hello { .. }
                    | FromGhostship::Forgotten
                    | FromGhostship::Result { .. }
                    | FromGhostship::LogLines { .. }
                    | FromGhostship::Inventory(_)
                    | FromGhostship::HostWatch(_)
                    | FromGhostship::Services(_)
                    // Kept above, for the id asked.
                    | FromGhostship::Lldp(_)
                    | FromGhostship::Vms(_)
                    | FromGhostship::Snmp(_)
                    | FromGhostship::SnmpCounters(_)
                    | FromGhostship::Scan(_)
                    | FromGhostship::Units { .. }
                    | FromGhostship::Inspected { .. }
                    | FromGhostship::RawInspected { .. }
                    | FromGhostship::Processes { .. }
                    | FromGhostship::Revealed { .. }
                    | FromGhostship::ContainerStats { .. }
                    | FromGhostship::HostLive { .. }
                    | FromGhostship::System { .. }
                    | FromGhostship::Storage(_)
                    | FromGhostship::Pruned { .. }
                    | FromGhostship::LogsPage(_)
                    | FromGhostship::Pods { .. }
                    | FromGhostship::Stacks(_)
                    | FromGhostship::UpdateProgress(_)
                    | FromGhostship::SelfUpdateStatus(_)
                    | FromGhostship::SelfUpdateAnswer { .. }
                    | FromGhostship::SelfUpdateDone(_)
                    | FromGhostship::StackFiles(_)
                    | FromGhostship::StackDone(_)
                    | FromGhostship::EngineInfo { .. }
                    | FromGhostship::OwnFile { .. }
                    | FromGhostship::Events { .. }
                    | FromGhostship::Images { .. }
                    | FromGhostship::AppFiles { .. }
                    | FromGhostship::ImportFiles { .. }
                    | FromGhostship::Templates { .. } => false,
                    // C5 Task 8: straight to the console's browser, only
                    // for a console opened on this machine; never stored.
                    FromGhostship::TerminalOutput(page) => {
                        super::consoles::output(&machine, &page.session, &page.data);
                        false
                    }
                    FromGhostship::TerminalClosed(end) => {
                        super::consoles::closed(&machine, &end.session, &end.why);
                        false
                    }
                    FromGhostship::Allowed { allowed, unlocked_until, passkeys, passkey_once, code_ready, by_code } => {
                        keep_by_code(&db, &machine, by_code.as_deref());
                        // Turned on or off with the host's code (#628):
                        // asked from now on, or not any more.
                        let has = |word: &str| allowed.iter().take(crate::machines::MAX_WORDS).any(|one| one == word);
                        drop_unallowed_list(&mut held_list, has("containers"));
                        watches_host = knows_host_watch && has("hostwatch");
                        checks_services = knows_services && has("services");
                        reads_lldp = knows_lldp && has("lldp");
                        lists_vms = knows_vms && has("vms");
                        lists_scans = knows_scans && has("sweep");
                        reads_snmp = knows_snmp && has("snmp");
                        if !reads_snmp {
                            crate::network::switches::forget_counted(&machine);
                        }
                        keep_code_ready(&db, &machine, *code_ready);
                        // Before the limit below: the next approval needs it.
                        keep_passkeys(&db, &machine, passkeys, passkey_once.as_deref());
                        // Stored when it changed, at most a few times a
                        // minute; past that the latest waits for the next
                        // ping (never lost, never a flood).
                        let now_allowed = (allowed.clone(), *unlocked_until);
                        if last_allowed.as_ref() == Some(&now_allowed) {
                            // Back to what is stored: anything held is out of date.
                            pending_allowed = None;
                            false
                        } else {
                            allowed_stores.retain(|at: &Instant| at.elapsed() < Duration::from_secs(60));
                            if allowed_stores.len() < ALLOWED_PER_MINUTE {
                                allowed_stores.push(Instant::now());
                                last_allowed = Some(now_allowed);
                                pending_allowed = None;
                                true
                            } else {
                                pending_allowed = Some(message.clone());
                                false
                            }
                        }
                    }
                    FromGhostship::Stats(_) => !too_soon(&last_stats, READINGS_EVERY),
                    // C2: stored by keep_readings (they were dropped here
                    // before, so no report or registry list was ever kept).
                    FromGhostship::UpdateReport(_) => !too_soon(&last_updates, SHORT_LISTS_EVERY),
                    FromGhostship::Registries { .. } => !too_soon(&last_registries, SHORT_LISTS_EVERY),
                    FromGhostship::LogMatches { .. }
                    | FromGhostship::EventMatches { .. }
                    | FromGhostship::MetricMatches { .. } => match_kind(&message)
                        .and_then(|kind| last_matches.get(kind).copied())
                        .flatten()
                        .is_none_or(|at| at.elapsed() >= Duration::from_secs(1)),
                    FromGhostship::Containers { .. } => {
                        let taken = take_list(too_soon(&last_containers, CONTAINERS_EVERY), &mut lists_owed);
                        hold_list(&mut held_list, taken, &message);
                        taken
                    }
                    // Sent every 10 minutes: one a few minutes is plenty.
                    FromGhostship::Devices { .. } => {
                        !too_soon(&last_devices, DEVICES_EVERY) && take_devices(&machine)
                    }
                    // An update's outcome: a few a minute at most (a
                    // Ghostship can't fill the activity log).
                    FromGhostship::Updated { container, outcome, message, request, .. } => {
                        let taken = take_update(&machine, container);
                        if taken {
                            update_finished(&machine, container, *request, None, *outcome, message);
                        }
                        taken
                    }
                    // Suricata's alerts (step 50): a few reports a minute
                    // at most per machine, across reconnections.
                    FromGhostship::Security(_) => take_security(&machine),
                    // A summary: once per id, at most one every few minutes
                    // per machine (kept across reconnections). One already
                    // stored is only confirmed again.
                    FromGhostship::Away(summary) => match away_gate(&machine, summary.id) {
                        AwayGate::Store => {
                            // An update that ended while the link was down.
                            for update in summary.updates.iter().take(ghostship_proto::MAX_AWAY_UPDATES) {
                                update_finished(&machine, &update.container, update.request, Some(number), update.outcome, &update.message);
                            }
                            true
                        }
                        AwayGate::AlreadyStored => {
                            let Ok(sealed) = channel.seal(&ToGhostship::AwayKept(ghostship_proto::AwayKept { at: crate::web::now(), id: summary.id })) else { break };
                            if !send_within(&mut socket, Message::Binary(sealed.into())).await {
                                break;
                            }
                            false
                        }
                        AwayGate::TooSoon => false,
                    },
                };
                if !keep {
                    continue;
                }
                match &message {
                    FromGhostship::Stats(_) => last_stats = Some(Instant::now()),
                    FromGhostship::Containers { .. } => last_containers = Some(Instant::now()),
                    FromGhostship::Devices { .. } => last_devices = Some(Instant::now()),
                    FromGhostship::UpdateReport(_) => last_updates = Some(Instant::now()),
                    FromGhostship::Registries { .. } => last_registries = Some(Instant::now()),
                    FromGhostship::LogMatches { .. }
                    | FromGhostship::EventMatches { .. }
                    | FromGhostship::MetricMatches { .. } => {
                        if let Some(last) = match_kind(&message).and_then(|kind| last_matches.get_mut(kind)) {
                            *last = Some(Instant::now());
                        }
                    }
                    _ => {}
                }
                let away_id = match &message {
                    FromGhostship::Away(summary) => Some(summary.id),
                    _ => None,
                };
                match store(&db, &machine, key, message).await {
                    Some(false) => break,
                    Some(true) => {
                        // Stored: Ghostship may forget it.
                        if let Some(id) = away_id {
                            away_stored(&machine, id);
                            let Ok(sealed) = channel.seal(&ToGhostship::AwayKept(ghostship_proto::AwayKept { at: crate::web::now(), id })) else { break };
                            if !send_within(&mut socket, Message::Binary(sealed.into())).await {
                                break;
                            }
                        }
                    }
                    None => {}
                }
            }
        }
    }
    hub.close(&machine, number);
    send_within(&mut socket, Message::Close(None)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_early_list_is_taken_only_as_often_as_one_was_asked_for() {
        let mut owed = 0;
        assert!(take_list(false, &mut owed));
        assert!(!take_list(true, &mut owed));
        owed = 1;
        assert!(take_list(false, &mut owed), "a due list uses nothing");
        assert!(take_list(true, &mut owed));
        assert!(!take_list(true, &mut owed));
    }

    #[test]
    fn a_list_that_comes_too_soon_is_held_and_the_newest_wins() {
        let list = |why: &str| FromGhostship::Containers {
            at: 0,
            containers: Vec::new(),
            problem: Some(why.to_string()),
        };
        let mut held: HeldList = None;
        hold_list(&mut held, false, &list("first"));
        let due = held.as_ref().map(|held| held.0);
        hold_list(&mut held, false, &list("second"));
        assert_eq!(
            held.as_ref().map(|held| held.0),
            due,
            "no later than before"
        );
        assert_eq!(held.as_ref().map(|held| &held.1), Some(&list("second")));
        hold_list(&mut held, true, &list("third"));
        assert!(held.is_none());
        hold_list(&mut held, false, &list("fourth"));
        drop_unallowed_list(&mut held, true);
        assert!(held.is_some(), "still allowed");
        drop_unallowed_list(&mut held, false);
        assert!(held.is_none(), "containers were withdrawn");
    }

    #[test]
    fn a_result_goes_to_the_request_it_ends() {
        use ghostship_proto::UpdateOutcome::{PutBack, Updated};
        let got = |waiting: &mut Outcome| waiting.0.try_recv().ok().map(|(outcome, _)| outcome);
        let mut first = await_update("m-ids", "web", 1, 5);
        let mut second = await_update("m-ids", "web", 2, 5);
        update_finished("m-ids", "web", Some(2), None, Updated, "");
        assert_eq!(got(&mut first), None);
        assert_eq!(got(&mut second), Some(Updated));
        // One of a request nobody waits for ends nothing.
        update_finished("m-ids", "web", Some(9), Some(8), PutBack, "");
        assert_eq!(got(&mut first), None);
        // Without an id, a summary can't end what was asked on its own
        // connection, only what was asked before it.
        update_finished("m-ids", "web", None, Some(5), PutBack, "");
        assert_eq!(got(&mut first), None);
        update_finished("m-ids", "web", None, Some(6), PutBack, "");
        assert_eq!(got(&mut first), Some(PutBack));
    }
}
