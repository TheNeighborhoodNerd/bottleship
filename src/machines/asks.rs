//! Bottleship asks a Ghostship about one container, its storage, its log
//! over a time window and its pods (containers plans C1 task 5, C5 task 2b).
//! A request goes only to a Ghostship whose hello listed the feature and
//! whose machine gives the allow word; anything else is refused here and
//! never sent. What comes back is cleaned again here: Ghostship hides
//! secrets by rule, and Bottleship does not take that on trust.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ghostship_proto::ToGhostship;
use ghostship_proto::inspect::{
    ContainerDetails, ContainerLive, FEATURE_CONTAINER_STATS, FEATURE_INSPECT, hide_args,
    hide_value,
};
use ghostship_proto::logs::{FEATURE_LOG_SEARCH, LogsPage, MAX_LOG_PAGES};
use ghostship_proto::podman::{FEATURE_PODS, MAX_PODS, Pod, PodAction};
use ghostship_proto::storage::{
    DiskTotals, FEATURE_PRUNE, FEATURE_STORAGE, ImageUse, MAX_ITEMS, MAX_PRUNE_NAMES, NetworkUse,
    PruneWhat, Pruned, StoragePage, StoragePart, VolumeUse,
};

use ghostship_proto::stacks::{
    FEATURE_STACK_FILES, FEATURE_STACKS, StackAction, StackDone, StackFile, StackFileMark,
    StackKind, StackPlace,
};

use super::live::{Answer, Hub, Reply};

/// How long a stack write or action may take (Ghostship gives up at five
/// minutes and still answers).
pub const STACK_ANSWER_SECONDS: u64 = 310;

/// A deploy's or an undo's host may first download what it lacks (#686).
fn stack_wait(downloads: bool) -> u64 {
    match downloads {
        true => STACK_ANSWER_SECONDS + ghostship_proto::stacks::PRE_PULL_SECONDS,
        false => STACK_ANSWER_SECONDS,
    }
}

/// A stack write as a page asks for it (the request without its id and time).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackWrite {
    pub place: StackPlace,
    pub files: Vec<StackFile>,
    pub remove: Vec<String>,
    pub expect: Vec<StackFileMark>,
    pub deploy: bool,
    pub put_back_on_failure: bool,
}
use ghostship_proto::system::{SystemAsk, SystemPart};

use super::{Machine, words};

/// How long [`super::Hub::own_file`] waits.
const OWN_FILE_SECONDS: u64 = 10;

/// The feature word a Ghostship must list for `request`, for the requests
/// of C1 and C5; `None` for every other request.
pub fn feature_for(request: &ToGhostship) -> Option<&'static str> {
    match request {
        ToGhostship::ApproveAllowed(_) => Some(ghostship_proto::passkey::FEATURE_PASSKEY),
        ToGhostship::ProgressAsk(_) => Some(ghostship_proto::progress::FEATURE_UPDATE_PROGRESS),
        ToGhostship::UpdateIds(_) => Some(ghostship_proto::FEATURE_UPDATE_IDS),
        ToGhostship::SelfUpdateAsk(_)
        | ToGhostship::SelfUpdate(_)
        | ToGhostship::SelfUpdateKept(_) => Some(ghostship_proto::self_update::FEATURE_SELF_UPDATE),
        ToGhostship::Inspect(_) => Some(FEATURE_INSPECT),
        ToGhostship::RawInspect(_) => Some(ghostship_proto::raw_inspect::FEATURE_RAW_INSPECT),
        ToGhostship::Processes(_) => Some(ghostship_proto::processes::FEATURE_PROCESSES),
        ToGhostship::Reveal(_) => Some(ghostship_proto::reveal::FEATURE_REVEAL),
        ToGhostship::PodCreate(_) => Some(ghostship_proto::podman::FEATURE_POD_CREATE),
        // One that replaces a container needs a Ghostship that keeps what
        // the form doesn't show.
        ToGhostship::ContainerCreate(asked) if asked.replace || asked.from.is_some() => {
            Some(ghostship_proto::create::FEATURE_EDIT_KEEPS)
        }
        ToGhostship::ContainerCreate(_) | ToGhostship::Recreate(_) => {
            Some(ghostship_proto::create::FEATURE_CREATE)
        }
        ToGhostship::EngineInfo(_) => Some(ghostship_proto::engine_info::FEATURE_ENGINE_INFO),
        ToGhostship::OwnFile(_) => Some(ghostship_proto::own_file::FEATURE_OWN_FILE),
        ToGhostship::Events(_) => Some(ghostship_proto::events::FEATURE_EVENTS),
        ToGhostship::Images(_) => Some(ghostship_proto::images::FEATURE_IMAGES),
        ToGhostship::AppFiles(_) => Some(ghostship_proto::app_files::FEATURE_APP_FILES),
        ToGhostship::ImportFiles(_) => Some(ghostship_proto::import_files::FEATURE),
        ToGhostship::Templates(_) => {
            Some(ghostship_proto::custom_templates::FEATURE_CUSTOM_TEMPLATES)
        }
        ToGhostship::StorageCreate(_) => {
            Some(ghostship_proto::storage_create::FEATURE_STORAGE_CREATE)
        }
        ToGhostship::TerminalOpen(_)
        | ToGhostship::TerminalInput(_)
        | ToGhostship::TerminalResize(_)
        | ToGhostship::TerminalClose(_) => Some(ghostship_proto::terminal::FEATURE_CONSOLE),
        ToGhostship::ContainerStats(_) => Some(FEATURE_CONTAINER_STATS),
        ToGhostship::System(request) => Some(request.ask.feature()),
        ToGhostship::SystemChange(_) => Some(ghostship_proto::host_changes::FEATURE_CHANGES),
        ToGhostship::HostLive(_) => Some(ghostship_proto::host_live::FEATURE_HOST_LIVE),
        ToGhostship::Storage(_) => Some(FEATURE_STORAGE),
        ToGhostship::Prune(_) => Some(FEATURE_PRUNE),
        ToGhostship::LogsRange(_) => Some(FEATURE_LOG_SEARCH),
        ToGhostship::Pods(_) | ToGhostship::PodAction(_) => Some(FEATURE_PODS),
        ToGhostship::RegistriesWanted(_)
        | ToGhostship::RegistryLogin(_)
        | ToGhostship::RegistryForget(_) => Some(ghostship_proto::registries::FEATURE_REGISTRIES),
        ToGhostship::ContainersNow(_) => Some(ghostship_proto::trouble::FEATURE_CONTAINERS_NOW),
        ToGhostship::UpdatesWanted(_) | ToGhostship::CheckUpdates(_) => {
            Some(ghostship_proto::updates::FEATURE_UPDATE_CHECK)
        }
        ToGhostship::StacksAsk(_) | ToGhostship::StackRead(_) => {
            Some(ghostship_proto::stacks::FEATURE_STACKS)
        }
        ToGhostship::StackWrite(_) | ToGhostship::StackAct(_) => {
            Some(ghostship_proto::stacks::FEATURE_STACK_FILES)
        }
        // C5 Task 2: kill, pause, resume and the health check.
        ToGhostship::Action(asked) if asked.action.is_new() => {
            Some(ghostship_proto::FEATURE_MORE_ACTIONS)
        }
        ToGhostship::ContainerChange(_) => Some(ghostship_proto::FEATURE_MORE_ACTIONS),
        _ => None,
    }
}

/// Why `machine` can't be sent a request needing `feature` and `word`, or
/// `None` if it can. (Ghostship checks the words again itself.)
pub fn refusal(machine: &Machine, feature: &str, word: &str) -> Option<String> {
    if !machine.paired {
        return Some(words::NOT_CONNECTED.to_string());
    }
    if !machine.features.iter().any(|given| given == feature) {
        return Some(words::UPDATE_GHOSTSHIP.to_string());
    }
    if !machine.allowed.iter().any(|given| given == word) {
        return Some(words::not_allowed(word));
    }
    None
}

// ------------------------------------------------------------ second pass

fn shown(text: &str, most: usize) -> String {
    super::words::redact(&super::clean(text, most))
}

fn shown_value(name: &str, value: &str) -> Option<String> {
    hide_value(name, value).map(|value| shown(&value, ghostship_proto::inspect::MAX_VALUE))
}

/// A Ghostship's details made safe again: every env, label, argument and
/// health output through the hiding rules and the redaction Bottleship uses
/// for log lines, then cut to fit as Ghostship would have.
pub fn cleaned(mut details: ContainerDetails) -> ContainerDetails {
    // What is altered here isn't shown exactly either: marked like what
    // Ghostship marks, so that no form sends it back.
    let mut not_whole: std::collections::BTreeSet<String> = details
        .not_whole
        .iter()
        .map(|what| super::clean(what, 220))
        .collect();
    for variable in &mut details.env {
        let name = super::clean(&variable.name, 200);
        let value = variable.value.take();
        variable.value = value.as_deref().and_then(|value| shown_value(&name, value));
        if name != variable.name || variable.value != value {
            not_whole.insert(format!("env:{name}"));
        }
        variable.name = name;
    }
    for (name, value) in &mut details.labels {
        let clean = super::clean(name, 200);
        let had = value.take();
        *value = had.as_deref().and_then(|value| shown_value(&clean, value));
        if clean != *name || *value != had {
            not_whole.insert(format!("label:{clean}"));
        }
        *name = clean;
    }
    for (field, words) in [
        ("command", &mut details.command),
        ("entrypoint", &mut details.entrypoint),
    ] {
        let safe: Vec<String> = hide_args(words)
            .iter()
            .map(|arg| shown(arg, ghostship_proto::inspect::MAX_VALUE))
            .collect();
        if safe != *words {
            not_whole.insert(field.to_string());
        }
        *words = safe;
    }
    details.not_whole = not_whole.into_iter().collect();
    details.retype = details
        .retype
        .iter()
        .take(ghostship_proto::inspect::MAX_ENV)
        .map(|what| super::clean(what, 220))
        .collect();
    if let Some(health) = &mut details.health {
        health.last_output = health
            .last_output
            .as_deref()
            .and_then(|output| shown_value("", output));
    }
    ghostship_proto::inspect::fit(&mut details);
    details
}

pub fn cleaned_pruned(removed: &[String], kept: &[(String, String)], freed: u64) -> Pruned {
    Pruned {
        removed: removed
            .iter()
            .take(MAX_PRUNE_NAMES)
            .map(|name| super::clean(name, 200))
            .collect(),
        kept: kept
            .iter()
            .take(MAX_PRUNE_NAMES)
            .map(|(name, why)| (super::clean(name, 200), super::clean(why, 300)))
            .collect(),
        freed,
    }
}

pub fn cleaned_pods(pods: &[Pod]) -> Vec<Pod> {
    pods.iter()
        .take(MAX_PODS)
        .map(|pod| {
            let mut pod = pod.clone();
            pod.name = super::clean(&pod.name, 128);
            pod.members.truncate(64);
            for member in &mut pod.members {
                member.name = super::clean(&member.name, 128);
            }
            pod
        })
        .collect()
}

// ------------------------------------------------------------ pages

/// A Ghostship from before 2026-12-26 refuses a compose stack's `.env` as a
/// bad name: said as what to do about it instead. (A newer one never does.)
pub fn older_dot_env(kind: StackKind, done: &mut StackDone) {
    if kind == StackKind::Compose
        && !done.ok
        && done
            .message
            .contains("\".env\" isn't a name Bottleship writes")
    {
        done.message = words::STACK_DOT_ENV_OLD.to_string();
    }
}

/// A stack write's or action's answer, cleaned: words short, output capped
/// and redacted, the summary made safe as the stored list's are.
pub fn cleaned_done(
    done: &ghostship_proto::stacks::StackDone,
) -> ghostship_proto::stacks::StackDone {
    ghostship_proto::stacks::StackDone {
        id: done.id,
        ok: done.ok,
        message: shown(&done.message, 300),
        watched: done
            .watched
            .iter()
            .take(ghostship_proto::stacks::MAX_STACK_FILES * 2)
            .map(|file| ghostship_proto::hostwatch::WatchedFile {
                path: super::clean(&file.path, 200),
                hmac: super::clean(&file.hmac, 64),
            })
            .collect(),
        summary: done.summary.as_ref().map(crate::stacks::store::cleaned),
        output: done
            .output
            .iter()
            .take(ghostship_proto::stacks::MAX_OUTPUT_LINES)
            .map(|line| {
                words::hide_log(&super::clean_log_line(line))
                    .chars()
                    .take(300)
                    .collect()
            })
            .collect(),
    }
}

/// Answers that come in pages, put together per request id.
#[derive(Default)]
pub(super) struct Pages {
    storage: HashMap<u64, BTreeMap<u32, StoragePage>>,
    logs: HashMap<u64, Vec<LogsPage>>,
    stack_files: HashMap<u64, BTreeMap<u32, ghostship_proto::stacks::StackFilesPage>>,
    /// Answers given up on (a bad page): their later pages are ignored.
    given_up: std::collections::HashSet<u64>,
}

/// The most answers being put together at once on one connection.
const AT_ONCE: usize = 4;

impl Pages {
    /// Drops answers nobody waits for any more (`waiting` says who does),
    /// so a request that timed out doesn't hold a place.
    pub(super) fn keep_waiting(&mut self, waiting: impl Fn(u64) -> bool) {
        self.storage.retain(|id, _| waiting(*id));
        self.logs.retain(|id, _| waiting(*id));
        self.stack_files.retain(|id, _| waiting(*id));
        self.given_up.retain(|id| waiting(*id));
    }

    fn give_up(&mut self, id: u64) {
        self.storage.remove(&id);
        self.logs.remove(&id);
        self.stack_files.remove(&id);
        self.given_up.insert(id);
    }

    /// The whole storage answer once its last page is in.
    pub(super) fn storage(&mut self, page: StoragePage) -> Option<(u64, Reply)> {
        let id = page.id;
        if self.given_up.contains(&id) {
            return None;
        }
        if page.pages == 0
            || page.pages > ghostship_proto::inventory::MAX_PAGES
            || page.page >= page.pages
        {
            self.give_up(id);
            return None;
        }
        if !self.storage.contains_key(&id) && self.storage.len() >= AT_ONCE {
            return None;
        }
        let pages = page.pages;
        let got = self.storage.entry(id).or_default();
        if got
            .values()
            .next()
            .is_some_and(|first| first.pages != pages)
        {
            self.give_up(id);
            return None;
        }
        got.insert(page.page, page);
        if got.len() < pages as usize {
            return None;
        }
        let whole = self.storage.remove(&id)?.into_values().collect();
        Some((id, Reply::StoragePages(whole)))
    }

    /// A stack's files once every page is in (C3).
    pub(super) fn stack_files(
        &mut self,
        page: ghostship_proto::stacks::StackFilesPage,
    ) -> Option<(u64, Reply)> {
        let id = page.id;
        if self.given_up.contains(&id) {
            return None;
        }
        if page.pages == 0
            || page.pages > ghostship_proto::inventory::MAX_PAGES
            || page.page >= page.pages
        {
            self.give_up(id);
            return None;
        }
        if !self.stack_files.contains_key(&id) && self.stack_files.len() >= AT_ONCE {
            return None;
        }
        let pages = page.pages;
        let got = self.stack_files.entry(id).or_default();
        if got
            .values()
            .next()
            .is_some_and(|first| first.pages != pages)
        {
            self.give_up(id);
            return None;
        }
        got.entry(page.page).or_insert(page);
        if got.len() < pages as usize {
            return None;
        }
        let whole = self.stack_files.remove(&id)?.into_values().collect();
        Some((id, Reply::StackFilePages(whole)))
    }

    /// The whole log search once its last page is in, lines cleaned and
    /// redacted as log lines always are.
    pub(super) fn logs(&mut self, mut page: LogsPage) -> Option<(u64, Reply)> {
        let id = page.id;
        if self.given_up.contains(&id) {
            return None;
        }
        if !self.logs.contains_key(&id) && self.logs.len() >= AT_ONCE {
            return None;
        }
        for line in &mut page.lines {
            line.text = super::words::hide_log(&super::clean_log_line(&line.text))
                .chars()
                .take(ghostship_proto::MAX_LOG_LINE)
                .collect();
        }
        let got = self.logs.entry(id).or_default();
        // A page sent twice counts once.
        if got.iter().any(|kept| kept.page == page.page) {
            return None;
        }
        got.push(page);
        if got.len() > MAX_LOG_PAGES as usize {
            self.give_up(id);
            return None;
        }
        // Whole once the last page and every page before it are here, in
        // whatever order they came.
        let whole = got.iter().find(|kept| kept.last).is_some_and(|last| {
            usize::try_from(last.page).is_ok_and(|pages| got.len() == pages + 1)
        });
        if !whole {
            return None;
        }
        let mut whole = self.logs.remove(&id)?;
        whole.sort_by_key(|page| page.page);
        Some((id, Reply::LogPages(whole)))
    }
}

// ------------------------------------------------------------ results

/// One machine's images, volumes and networks, from a storage answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Storage {
    pub at: i64,
    pub images: Vec<ImageUse>,
    pub volumes: Vec<VolumeUse>,
    pub networks: Vec<NetworkUse>,
    pub totals: DiskTotals,
    pub truncated: bool,
    /// Each container's writable layer, when the Ghostship sends it (C6 Task 10).
    pub container_sizes: Vec<ghostship_proto::storage::ContainerSpace>,
}

pub fn assemble_storage(pages: Vec<StoragePage>) -> Storage {
    let mut storage = Storage::default();
    for page in pages {
        storage.at = page.at;
        storage.truncated |= page.truncated;
        match page.part {
            StoragePart::Images(found) => storage.images.extend(found),
            StoragePart::Volumes(found) => storage.volumes.extend(found),
            StoragePart::Networks(found) => storage.networks.extend(found),
            StoragePart::Totals(totals) => storage.totals = totals,
            StoragePart::Containers(found) => storage.container_sizes.extend(found),
        }
    }
    storage.images.truncate(MAX_ITEMS);
    storage.volumes.truncate(MAX_ITEMS);
    storage.networks.truncate(MAX_ITEMS);
    storage.container_sizes.truncate(MAX_ITEMS);
    for space in &mut storage.container_sizes {
        space.name = super::clean(&space.name, 200);
    }
    for image in &mut storage.images {
        image.tags = image
            .tags
            .iter()
            .take(16)
            .map(|tag| super::clean(tag, 200))
            .collect();
    }
    for volume in &mut storage.volumes {
        volume.name = super::clean(&volume.name, 200);
        volume.kept = volume.kept.as_deref().map(|why| super::clean(why, 300));
    }
    for network in &mut storage.networks {
        network.name = super::clean(&network.name, 200);
        network.kept = network.kept.as_deref().map(|why| super::clean(why, 300));
    }
    storage
}

/// What a log search found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogsFound {
    pub lines: Vec<ghostship_proto::LogLine>,
    pub scanned: u32,
    pub cut: bool,
    pub oldest_ns: Option<i64>,
    /// The volume bars (C6 Task 7), when asked and given.
    pub counts: Option<ghostship_proto::logs::LogCounts>,
}

pub fn assemble_logs(pages: Vec<LogsPage>) -> LogsFound {
    let mut found = LogsFound::default();
    for page in pages {
        found.scanned = page.scanned;
        found.cut |= page.cut;
        if page.last {
            found.oldest_ns = page.oldest_ns;
            found.counts = page.counts;
        }
        found.lines.extend(page.lines);
    }
    found
}

/// A log search as a page asks for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogsAsk {
    pub container: String,
    pub since_ns: i64,
    pub until_ns: i64,
    pub contains: String,
    pub most: u32,
    /// `contains` is a regular expression; asked only of a Ghostship with
    /// [`ghostship_proto::logs::FEATURE_LOG_REGEX`].
    pub regex: bool,
    /// Volume bars wanted (0: none); dropped for a Ghostship without
    /// [`ghostship_proto::logs::FEATURE_LOG_COUNTS`].
    pub bars: u32,
    /// Keep the lines that do not match `contains`; asked only of a Ghostship with
    /// [`ghostship_proto::logs::FEATURE_LOG_FILTERS`].
    pub invert: bool,
    /// [`ghostship_proto::logs::STREAM_BOTH`], `STREAM_OUT` or `STREAM_ERR`; same feature.
    pub stream: u8,
}

/// How long a storage answer is kept, so the three parts of the page don't
/// each ask.
const STORAGE_KEPT: Duration = Duration::from_secs(60);
/// How old a kept storage answer may be for a count in a menu.
const STORAGE_COUNTS_KEPT: Duration = Duration::from_secs(600);
/// Removal and storage may take Ghostship up to two minutes.
const LONG_SECONDS: u64 = 130;
/// Ghostship gives saving and loading an image 10 minutes.
const LONG_IMAGE_SECONDS: u64 = 610;

type StorageKey = (std::path::PathBuf, String);
static STORAGE: std::sync::LazyLock<Mutex<HashMap<StorageKey, (Instant, Storage)>>> =
    std::sync::LazyLock::new(Mutex::default);

fn unexpected(reply: Reply) -> Answer {
    match reply {
        Reply::Result(_, why) => Answer::Refused(why),
        _ => Answer::NoAnswer,
    }
}

impl Hub {
    pub(super) async fn checked(
        &self,
        machine: &str,
        feature: &str,
        word: &str,
    ) -> Result<(), Answer> {
        self.checked_machine(machine, feature, word)
            .await
            .map(|_| ())
    }

    /// [`Self::checked`], giving the host back for what else is asked of it.
    pub(super) async fn checked_machine(
        &self,
        machine: &str,
        feature: &str,
        word: &str,
    ) -> Result<super::Machine, Answer> {
        let id = machine.to_string();
        let found = self
            .db()
            .call(move |db| super::get(db, &id))
            .await
            .map_err(|_| Answer::NoAnswer)?;
        let Some(found) = found else {
            return Err(Answer::Refused(words::NOT_CONNECTED.to_string()));
        };
        match refusal(&found, feature, word) {
            Some(why) => Err(Answer::Refused(why)),
            None => Ok(found),
        }
    }

    /// One container's details, secrets hidden by rule (twice).
    pub async fn inspect(
        &self,
        machine: &str,
        container: &str,
    ) -> Result<ContainerDetails, Answer> {
        self.checked(machine, FEATURE_INSPECT, "inspect").await?;
        let container = container.to_string();
        let reply = self
            .ask_reply_within(machine, super::live::ANSWER_SECONDS, |id| {
                ToGhostship::Inspect(ghostship_proto::inspect::InspectRequest {
                    id,
                    at: crate::web::now(),
                    container,
                })
            })
            .await?;
        match reply {
            Reply::Details(details) => Ok(*details),
            other => Err(unexpected(other)),
        }
    }

    /// The engine's own inspect answer for one container, pretty JSON with
    /// secrets hidden again here (C5 Task 5), and whether it was cut.
    pub async fn raw_inspect(
        &self,
        machine: &str,
        container: &str,
    ) -> Result<(serde_json::Value, bool), Answer> {
        self.checked(
            machine,
            ghostship_proto::raw_inspect::FEATURE_RAW_INSPECT,
            "inspect",
        )
        .await?;
        let container = container.to_string();
        let reply = self
            .ask_reply_within(machine, super::live::ANSWER_SECONDS, |id| {
                ToGhostship::RawInspect(ghostship_proto::raw_inspect::RawInspectRequest {
                    id,
                    at: crate::web::now(),
                    container,
                })
            })
            .await?;
        match reply {
            Reply::Raw(tree, cut) => Ok((*tree, cut)),
            other => Err(unexpected(other)),
        }
    }

    /// One hidden value of one container (C5 Task 7). The caller shows it
    /// once and keeps it nowhere.
    pub async fn reveal(
        &self,
        machine: &str,
        container: &str,
        kind: ghostship_proto::reveal::RevealKind,
        name: &str,
    ) -> Result<super::live::Revealed, Answer> {
        use ghostship_proto::reveal::{FEATURE_REVEAL, RevealRequest, WORD};
        self.checked(machine, FEATURE_INSPECT, "inspect").await?;
        self.checked(machine, FEATURE_REVEAL, WORD).await?;
        let (container, name) = (container.to_string(), name.to_string());
        let reply = self
            .ask_reply_within(machine, super::live::ANSWER_SECONDS, |id| {
                ToGhostship::Reveal(RevealRequest {
                    id,
                    at: crate::web::now(),
                    container,
                    kind,
                    name,
                })
            })
            .await?;
        match reply {
            Reply::Revealed(value) => Ok(value),
            other => Err(unexpected(other)),
        }
    }

    /// One container's processes (C5 Task 6), hidden again here.
    pub async fn processes(
        &self,
        machine: &str,
        container: &str,
    ) -> Result<ghostship_proto::processes::ProcessList, Answer> {
        use ghostship_proto::processes::{FEATURE_PROCESSES, ProcessesRequest, WORD};
        self.checked(machine, FEATURE_PROCESSES, WORD).await?;
        let container = container.to_string();
        let reply = self
            .ask_reply_within(machine, super::live::ANSWER_SECONDS, |id| {
                ToGhostship::Processes(ProcessesRequest {
                    id,
                    at: crate::web::now(),
                    container,
                })
            })
            .await?;
        match reply {
            Reply::Processes(list) => Ok(list),
            other => Err(unexpected(other)),
        }
    }

    /// Something about the host itself (its System tab).
    async fn system(&self, machine: &str, ask: SystemAsk) -> Result<SystemPart, Answer> {
        self.system_within(machine, super::live::ANSWER_SECONDS, ask)
            .await
    }

    async fn system_within(
        &self,
        machine: &str,
        seconds: u64,
        ask: SystemAsk,
    ) -> Result<SystemPart, Answer> {
        self.checked(machine, ask.feature(), ask.word()).await?;
        let reply = self
            .ask_reply_within(machine, seconds, |id| {
                ToGhostship::System(ghostship_proto::system::SystemRequest {
                    id,
                    at: crate::web::now(),
                    ask,
                })
            })
            .await?;
        match reply {
            Reply::System(part) => Ok(*part),
            other => Err(unexpected(other)),
        }
    }

    /// One change to the host itself, with a code of its own.
    pub async fn system_change(
        &self,
        machine: &str,
        code: String,
        change: ghostship_proto::host_changes::SystemChange,
    ) -> Answer {
        use ghostship_proto::host_changes::{CHANGE_SECONDS, FEATURE_CHANGES, SystemChangeRequest};
        for word in change.words() {
            if let Err(refused) = self.checked(machine, FEATURE_CHANGES, word).await {
                return refused;
            }
        }
        // Keep and Go back are quick, and pressed while someone watches.
        let seconds = if change.needs_code() {
            CHANGE_SECONDS + 10
        } else {
            15
        };
        let came = self
            .ask_reply_within(machine, seconds, |id| {
                ToGhostship::SystemChange(SystemChangeRequest {
                    id,
                    at: crate::web::now(),
                    code,
                    change,
                })
            })
            .await;
        match came {
            Ok(Reply::Result(true, said)) => Answer::Done(said),
            Ok(Reply::Result(false, why)) => {
                if why == ghostship_proto::CODE_WRONG {
                    self.wrong_code(machine).await;
                }
                Answer::Refused(why)
            }
            Ok(_) => Answer::NoAnswer,
            Err(answer) => answer,
        }
    }

    /// Lines of the host's journal, newest first.
    pub async fn journal(
        &self,
        machine: &str,
        ask: ghostship_proto::system::JournalAsk,
    ) -> Result<ghostship_proto::system::JournalPage, Answer> {
        match self.system(machine, SystemAsk::Logs(ask)).await? {
            SystemPart::Logs(found) => Ok(found),
            _ => Err(Answer::NoAnswer),
        }
    }

    /// How many messages the host's journal has over time.
    pub async fn journal_bars(
        &self,
        machine: &str,
        ask: ghostship_proto::system::BarsAsk,
    ) -> Result<ghostship_proto::system::Bars, Answer> {
        match self.system(machine, SystemAsk::LogBars(ask)).await? {
            SystemPart::LogBars(found) => Ok(found),
            _ => Err(Answer::NoAnswer),
        }
    }

    /// The host's disks and what is on them.
    pub async fn host_disks(
        &self,
        machine: &str,
    ) -> Result<ghostship_proto::host_sheets::DiskSheet, Answer> {
        match self.system(machine, SystemAsk::Disks).await? {
            SystemPart::Disks(found) => Ok(found),
            _ => Err(Answer::NoAnswer),
        }
    }

    /// The host's network settings. While new ones may be starting
    /// (`moving`) it isn't waited for long: the page looks again.
    pub async fn host_network(
        &self,
        machine: &str,
        moving: bool,
    ) -> Result<ghostship_proto::host_sheets::NetworkSheet, Answer> {
        let seconds = if moving {
            4
        } else {
            super::live::ANSWER_SECONDS
        };
        match self
            .system_within(machine, seconds, SystemAsk::Network)
            .await?
        {
            SystemPart::Network(found) => Ok(found),
            _ => Err(Answer::NoAnswer),
        }
    }

    /// The people with an account on the host.
    pub async fn host_accounts(
        &self,
        machine: &str,
    ) -> Result<ghostship_proto::host_sheets::AccountSheet, Answer> {
        match self.system(machine, SystemAsk::Accounts).await? {
            SystemPart::Accounts(found) => Ok(found),
            _ => Err(Answer::NoAnswer),
        }
    }

    /// The engine's events after `after_ns` (C5 Task 11): oldest first,
    /// and whether older ones were left out.
    pub async fn events(
        &self,
        machine: &str,
        after_ns: i64,
        kinds: Vec<ghostship_proto::events::EventKind>,
    ) -> Result<(Vec<ghostship_proto::events::EngineEvent>, bool), Answer> {
        use ghostship_proto::events::{EventsRequest, FEATURE_EVENTS, WORD};
        self.checked(machine, FEATURE_EVENTS, WORD).await?;
        let reply = self
            .ask_reply_within(machine, super::live::ANSWER_SECONDS, |id| {
                ToGhostship::Events(EventsRequest {
                    id,
                    at: crate::web::now(),
                    after_ns,
                    kinds,
                })
            })
            .await?;
        match reply {
            Reply::Events(events, cut) => Ok((events, cut)),
            other => Err(unexpected(other)),
        }
    }

    /// Download an image with the machine's own registry login (C5 Task
    /// 9). Answered when it starts; the outcome follows like an update's,
    /// under [`ghostship_proto::images::OUTCOME_NAME`].
    pub async fn pull_image(&self, machine: &str, image: &str) -> Answer {
        use ghostship_proto::images::{FEATURE_IMAGES, ImageAct, OUTCOME_NAME, WORD};
        if let Err(answer) = self.checked(machine, FEATURE_IMAGES, WORD).await {
            return answer;
        }
        super::live::expect_update(machine, OUTCOME_NAME);
        let act = ImageAct::Pull {
            image: image.to_string(),
        };
        let answer = self
            .image_said(machine, act, super::live::ANSWER_SECONDS)
            .await;
        if !matches!(answer, Answer::Done(_) | Answer::NoAnswer) {
            super::live::forget_update(machine, OUTCOME_NAME);
        }
        answer
    }

    /// Name, save or take an upload's page (C5 Task 9): plain words back.
    /// Saving a container and loading an upload may take 10 minutes.
    pub async fn image_act(&self, machine: &str, act: ghostship_proto::images::ImageAct) -> Answer {
        use ghostship_proto::images::{FEATURE_IMAGES, ImageAct, WORD};
        if let Err(answer) = self.checked(machine, FEATURE_IMAGES, WORD).await {
            return answer;
        }
        let changes_list = matches!(
            act,
            ImageAct::Tag { .. } | ImageAct::Commit { .. } | ImageAct::ImportEnd { .. }
        );
        let seconds = match act {
            ImageAct::Commit { .. } | ImageAct::ImportEnd { .. } => LONG_IMAGE_SECONDS,
            _ => super::live::ANSWER_SECONDS,
        };
        let answer = self.image_said(machine, act, seconds).await;
        if changes_list {
            STORAGE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&(self.db().data_dir().to_path_buf(), machine.to_string()));
        }
        answer
    }

    /// Images on Docker Hub, searched by the machine's engine (C5 Task 9).
    pub async fn image_search(
        &self,
        machine: &str,
        term: &str,
    ) -> Result<Vec<ghostship_proto::images::SearchHit>, Answer> {
        use ghostship_proto::images::{FEATURE_IMAGES, ImageAct, ImagesDone, WORD};
        self.checked(machine, FEATURE_IMAGES, WORD).await?;
        let act = ImageAct::Search {
            term: term.to_string(),
        };
        match self
            .image_reply(machine, act, super::live::ANSWER_SECONDS)
            .await?
        {
            Reply::Images(ImagesDone::Found(hits)) => Ok(hits),
            other => Err(unexpected(other)),
        }
    }

    /// Saves an image to a file on the machine for download; its size.
    pub async fn image_export_start(
        &self,
        machine: &str,
        image: &str,
        export: &str,
    ) -> Result<u64, Answer> {
        use ghostship_proto::images::{FEATURE_IMAGES, ImageAct, ImagesDone, WORD};
        self.checked(machine, FEATURE_IMAGES, WORD).await?;
        let act = ImageAct::ExportStart {
            image: image.to_string(),
            export: export.to_string(),
        };
        match self.image_reply(machine, act, LONG_IMAGE_SECONDS).await? {
            Reply::Images(ImagesDone::Export { size }) => Ok(size),
            other => Err(unexpected(other)),
        }
    }

    /// One page of a download, and whether it is the last.
    pub async fn image_export_page(
        &self,
        machine: &str,
        export: &str,
        offset: u64,
    ) -> Result<(Vec<u8>, bool), Answer> {
        use ghostship_proto::images::{ImageAct, ImagesDone, PAGE_BYTES};
        let act = ImageAct::ExportPage {
            export: export.to_string(),
            offset,
        };
        match self
            .image_reply(machine, act, super::live::ANSWER_SECONDS)
            .await?
        {
            Reply::Images(ImagesDone::Page { data, last }) => {
                let page =
                    ghostship_proto::terminal::decode(&data, PAGE_BYTES).ok_or(Answer::NoAnswer)?;
                Ok((page, last))
            }
            other => Err(unexpected(other)),
        }
    }

    /// Asks for a copy of an app's file (an import from its host); its size,
    /// or `None` when the container has no such file.
    pub async fn app_file_start(
        &self,
        machine: &str,
        container: &str,
        app: ghostship_proto::app_files::App,
        part: ghostship_proto::app_files::Part,
        copy: &str,
    ) -> Result<Option<u64>, Answer> {
        use ghostship_proto::app_files::{AppFilesAct, AppFilesDone, FEATURE_APP_FILES, WORD};
        self.checked(machine, FEATURE_APP_FILES, WORD).await?;
        let act = AppFilesAct::Start {
            container: container.to_string(),
            app,
            part,
            copy: copy.to_string(),
        };
        match self.app_files(machine, act, LONG_IMAGE_SECONDS).await? {
            Reply::AppFiles(AppFilesDone::Ready { size }) => Ok(Some(size)),
            Reply::AppFiles(AppFilesDone::Missing) => Ok(None),
            other => Err(unexpected(other)),
        }
    }

    /// One page of a copy, and whether it is the last.
    pub async fn app_file_page(
        &self,
        machine: &str,
        copy: &str,
        offset: u64,
    ) -> Result<(Vec<u8>, bool), Answer> {
        use ghostship_proto::app_files::{AppFilesAct, AppFilesDone};
        let act = AppFilesAct::Page {
            copy: copy.to_string(),
            offset,
        };
        match self
            .app_files(machine, act, super::live::ANSWER_SECONDS)
            .await?
        {
            Reply::AppFiles(AppFilesDone::Page { data, last }) => {
                let most = ghostship_proto::images::PAGE_BYTES;
                let page =
                    ghostship_proto::terminal::decode(&data, most).ok_or(Answer::NoAnswer)?;
                Ok((page, last))
            }
            other => Err(unexpected(other)),
        }
    }

    /// Has the host drop a copy. It does so by itself later, if this is lost.
    pub async fn app_file_end(&self, machine: &str, copy: &str) {
        let act = ghostship_proto::app_files::AppFilesAct::End {
            copy: copy.to_string(),
        };
        let _ = self
            .app_files(machine, act, super::live::ANSWER_SECONDS)
            .await;
    }

    async fn app_files(
        &self,
        machine: &str,
        act: ghostship_proto::app_files::AppFilesAct,
        seconds: u64,
    ) -> Result<Reply, Answer> {
        self.ask_reply_within(machine, seconds, |id| {
            ToGhostship::AppFiles(ghostship_proto::app_files::AppFilesRequest {
                id,
                at: crate::web::now(),
                act,
            })
        })
        .await
    }

    /// Asks a host for the files an import knows there. Also when it doesn't
    /// allow that: it says then what is missing.
    pub async fn import_files_look(
        &self,
        machine: &str,
        list: ghostship_proto::import_files::List,
    ) -> Result<ghostship_proto::import_files::Done, Answer> {
        use ghostship_proto::import_files::{Act, SEARCH_SECONDS};
        self.import_files(machine, Act::Look { list }, SEARCH_SECONDS + 5)
            .await
    }

    /// Has the host copy a found file, by the number it gave.
    pub async fn import_file_copy(
        &self,
        machine: &str,
        number: &str,
    ) -> Result<ghostship_proto::import_files::Done, Answer> {
        use ghostship_proto::import_files::{Act, FEATURE, WORD};
        self.checked(machine, FEATURE, WORD).await?;
        let number = number.to_string();
        self.import_files(machine, Act::Copy { number }, LONG_IMAGE_SECONDS)
            .await
    }

    pub async fn import_file_page(
        &self,
        machine: &str,
        copy: &str,
        part: ghostship_proto::import_files::Part,
        offset: u64,
    ) -> Result<Vec<u8>, Answer> {
        use ghostship_proto::import_files::{Act, Done};
        let act = Act::Page {
            copy: copy.to_string(),
            part,
            offset,
        };
        match self
            .import_files(machine, act, super::live::ANSWER_SECONDS)
            .await?
        {
            Done::Page { data, .. } => {
                let most = ghostship_proto::images::PAGE_BYTES;
                ghostship_proto::terminal::decode(&data, most).ok_or(Answer::NoAnswer)
            }
            _ => Err(Answer::NoAnswer),
        }
    }

    /// Has the host drop a copy. It does so by itself soon, if this is lost.
    pub async fn import_file_end(&self, machine: &str, copy: &str) {
        let act = ghostship_proto::import_files::Act::End {
            copy: copy.to_string(),
        };
        let _ = self
            .import_files(machine, act, super::live::ANSWER_SECONDS)
            .await;
    }

    async fn import_files(
        &self,
        machine: &str,
        act: ghostship_proto::import_files::Act,
        seconds: u64,
    ) -> Result<ghostship_proto::import_files::Done, Answer> {
        let reply = self
            .ask_reply_within(machine, seconds, |id| {
                ToGhostship::ImportFiles(ghostship_proto::import_files::Request {
                    id,
                    at: crate::web::now(),
                    act,
                })
            })
            .await?;
        match reply {
            Reply::ImportFiles(done) => Ok(done),
            other => Err(unexpected(other)),
        }
    }

    async fn image_reply(
        &self,
        machine: &str,
        act: ghostship_proto::images::ImageAct,
        seconds: u64,
    ) -> Result<Reply, Answer> {
        self.ask_reply_within(machine, seconds, |id| {
            ToGhostship::Images(ghostship_proto::images::ImagesRequest {
                id,
                at: crate::web::now(),
                act,
            })
        })
        .await
    }

    async fn image_said(
        &self,
        machine: &str,
        act: ghostship_proto::images::ImageAct,
        seconds: u64,
    ) -> Answer {
        match self.image_reply(machine, act, seconds).await {
            Ok(Reply::Result(true, said)) => Answer::Done(said),
            Ok(other) => unexpected(other),
            Err(answer) => answer,
        }
    }

    /// An admin's own templates on the machine (C5 Task 14). The text is
    /// read for whoever asked and never kept here.
    async fn templates_ask(
        &self,
        machine: &str,
        act: ghostship_proto::custom_templates::TemplateAct,
    ) -> Result<Reply, Answer> {
        use ghostship_proto::custom_templates::{FEATURE_CUSTOM_TEMPLATES, TemplatesRequest, WORD};
        self.checked(machine, FEATURE_CUSTOM_TEMPLATES, WORD)
            .await?;
        self.ask_reply_within(machine, super::live::ANSWER_SECONDS, |id| {
            ToGhostship::Templates(TemplatesRequest {
                id,
                at: crate::web::now(),
                act,
            })
        })
        .await
    }

    pub async fn templates_list(
        &self,
        machine: &str,
    ) -> Result<Vec<ghostship_proto::custom_templates::TemplateSummary>, Answer> {
        use ghostship_proto::custom_templates::{TemplateAct, TemplatesDone};
        match self.templates_ask(machine, TemplateAct::List).await? {
            Reply::Templates(TemplatesDone::Listed(listed)) => Ok(listed),
            other => Err(unexpected(other)),
        }
    }

    pub async fn template_text(&self, machine: &str, key: &str) -> Result<String, Answer> {
        use ghostship_proto::custom_templates::{TemplateAct, TemplatesDone};
        let act = TemplateAct::Read {
            key: key.to_string(),
        };
        match self.templates_ask(machine, act).await? {
            Reply::Templates(TemplatesDone::Text(text)) => Ok(text),
            other => Err(unexpected(other)),
        }
    }

    /// Saves or removes one: plain words back.
    pub async fn template_change(
        &self,
        machine: &str,
        act: ghostship_proto::custom_templates::TemplateAct,
    ) -> Answer {
        match self.templates_ask(machine, act).await {
            Ok(Reply::Result(true, said)) => Answer::Done(said),
            Ok(other) => unexpected(other),
            Err(answer) => answer,
        }
    }

    /// The machine's engine (C5 Task 12).
    pub async fn engine_info(
        &self,
        machine: &str,
    ) -> Result<ghostship_proto::engine_info::EngineInfo, Answer> {
        use ghostship_proto::engine_info::{EngineInfoRequest, FEATURE_ENGINE_INFO, WORD};
        self.checked(machine, FEATURE_ENGINE_INFO, WORD).await?;
        let reply = self
            .ask_reply_within(machine, super::live::ANSWER_SECONDS, |id| {
                ToGhostship::EngineInfo(EngineInfoRequest {
                    id,
                    at: crate::web::now(),
                })
            })
            .await?;
        match reply {
            Reply::EngineInfo(info) => Ok(*info),
            other => Err(unexpected(other)),
        }
    }

    /// What the host's Ghostship was started with (#685), for a new file
    /// that keeps it. No allow word: it is only about itself, and only the
    /// Admin's page with the file asks. `None`: an older Ghostship, one that
    /// isn't connected, or no answer.
    pub async fn own_file(
        &self,
        machine: &super::Machine,
    ) -> Option<ghostship_proto::own_file::OwnFile> {
        use ghostship_proto::own_file::{FEATURE_OWN_FILE, OwnFileRequest};
        if !machine.paired || !machine.features.iter().any(|one| one == FEATURE_OWN_FILE) {
            return None;
        }
        // A page waits for this, and it is quick to answer.
        let reply = self
            .ask_reply_within(&machine.id, OWN_FILE_SECONDS, |id| {
                ToGhostship::OwnFile(OwnFileRequest {
                    id,
                    at: crate::web::now(),
                })
            })
            .await;
        match reply {
            Ok(Reply::OwnFile(file)) => Some(*file),
            _ => None,
        }
    }

    /// One container's use now.
    pub async fn container_stats(
        &self,
        machine: &str,
        container: &str,
    ) -> Result<ContainerLive, Answer> {
        self.checked(machine, FEATURE_CONTAINER_STATS, "containers")
            .await?;
        let container = container.to_string();
        let reply = self
            .ask_reply_within(machine, super::live::ANSWER_SECONDS, |id| {
                ToGhostship::ContainerStats(ghostship_proto::inspect::ContainerStatsRequest {
                    id,
                    at: crate::web::now(),
                    container,
                })
            })
            .await?;
        match reply {
            Reply::Live(live) => Ok(live),
            other => Err(unexpected(other)),
        }
    }

    /// The machine's images, volumes and networks; kept a minute.
    /// The last storage answer for a machine if it is under ten minutes old, without asking
    /// anyone (for the counts in a menu), and whether it is still fresh (under a minute).
    pub fn storage_kept(&self, machine: &str) -> Option<(Storage, bool)> {
        let key = (self.db().data_dir().to_path_buf(), machine.to_string());
        let map = STORAGE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (at, kept) = map.get(&key)?;
        (at.elapsed() < STORAGE_COUNTS_KEPT).then(|| (kept.clone(), at.elapsed() < STORAGE_KEPT))
    }

    pub async fn storage(&self, machine: &str) -> Result<Storage, Answer> {
        self.checked(machine, FEATURE_STORAGE, "containers").await?;
        let key = (self.db().data_dir().to_path_buf(), machine.to_string());
        if let Some((at, kept)) = STORAGE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key)
            && at.elapsed() < STORAGE_KEPT
        {
            return Ok(kept.clone());
        }
        let container_sizes = self
            .checked(
                machine,
                ghostship_proto::storage::FEATURE_CONTAINER_SIZES,
                "containers",
            )
            .await
            .is_ok();
        let reply = self
            .ask_reply_within(machine, LONG_SECONDS, |id| {
                ToGhostship::Storage(ghostship_proto::storage::StorageRequest {
                    id,
                    at: crate::web::now(),
                    container_sizes,
                })
            })
            .await?;
        let storage = match reply {
            Reply::StoragePages(pages) => assemble_storage(pages),
            other => return Err(unexpected(other)),
        };
        STORAGE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key, (Instant::now(), storage.clone()));
        Ok(storage)
    }

    /// Removes what `what` names on the machine (Ghostship's rules decide
    /// what stays).
    pub async fn prune(&self, machine: &str, what: PruneWhat) -> Result<Pruned, Answer> {
        self.checked(machine, FEATURE_PRUNE, what.word()).await?;
        let reply = self
            .ask_reply_within(machine, LONG_SECONDS, |id| {
                ToGhostship::Prune(ghostship_proto::storage::PruneRequest {
                    id,
                    at: crate::web::now(),
                    what,
                })
            })
            .await;
        // Whatever happened, the kept list is out of date now.
        STORAGE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&(self.db().data_dir().to_path_buf(), machine.to_string()));
        match reply? {
            Reply::Pruned(done) => Ok(done),
            other => Err(unexpected(other)),
        }
    }

    /// Make a volume or a network (C5 Task 10).
    pub async fn storage_create(
        &self,
        machine: &str,
        made: ghostship_proto::storage_create::Made,
    ) -> Answer {
        use ghostship_proto::storage_create::{FEATURE_STORAGE_CREATE, StorageCreateRequest, WORD};
        if let Err(answer) = self.checked(machine, FEATURE_STORAGE_CREATE, WORD).await {
            return answer;
        }
        let answer = self
            .ask(machine, |id| {
                ToGhostship::StorageCreate(StorageCreateRequest {
                    id,
                    at: crate::web::now(),
                    made,
                })
            })
            .await;
        // The lists are out of date now.
        STORAGE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&(self.db().data_dir().to_path_buf(), machine.to_string()));
        answer
    }

    /// A container's log over a time window, searched.
    pub async fn logs_range(&self, machine: &str, asked: LogsAsk) -> Result<LogsFound, Answer> {
        self.checked(machine, FEATURE_LOG_SEARCH, "logs").await?;
        // An older Ghostship refuses a request with the regex field: never sent to one.
        if asked.regex {
            self.checked(machine, ghostship_proto::logs::FEATURE_LOG_REGEX, "logs")
                .await?;
        }
        // An older Ghostship refuses the filter fields: never sent to one (the page says so).
        if asked.invert || asked.stream != ghostship_proto::logs::STREAM_BOTH {
            self.checked(machine, ghostship_proto::logs::FEATURE_LOG_FILTERS, "logs")
                .await?;
        }
        // The bars are a nice-to-have: an older Ghostship just gets none asked.
        let bars = if asked.bars > 0
            && self
                .checked(machine, ghostship_proto::logs::FEATURE_LOG_COUNTS, "logs")
                .await
                .is_ok()
        {
            asked.bars.min(ghostship_proto::logs::MAX_BARS)
        } else {
            0
        };
        let reply = self
            .ask_reply_within(machine, LONG_SECONDS, |id| {
                ToGhostship::LogsRange(ghostship_proto::logs::LogsRangeRequest {
                    id,
                    at: crate::web::now(),
                    container: asked.container,
                    since_ns: asked.since_ns,
                    until_ns: asked.until_ns,
                    contains: asked.contains,
                    most: asked.most,
                    regex: asked.regex,
                    bars,
                    invert: asked.invert,
                    stream: asked.stream,
                })
            })
            .await?;
        match reply {
            Reply::LogPages(pages) => Ok(assemble_logs(pages)),
            other => Err(unexpected(other)),
        }
    }

    /// The machine's pods (Podman).
    pub async fn pods(&self, machine: &str) -> Result<Vec<Pod>, Answer> {
        self.checked(machine, FEATURE_PODS, "pods").await?;
        let reply = self
            .ask_reply_within(machine, super::live::ANSWER_SECONDS, |id| {
                ToGhostship::Pods(ghostship_proto::podman::PodsRequest {
                    id,
                    at: crate::web::now(),
                })
            })
            .await?;
        match reply {
            Reply::Pods(pods) => Ok(pods),
            other => Err(unexpected(other)),
        }
    }

    /// The machine's stacks as last listed (never asked here: the session
    /// asks with the inventory). Refused as other container asks are.
    pub async fn stacks(
        &self,
        machine: &str,
    ) -> Result<crate::stacks::store::StoredStacks, Answer> {
        self.checked(machine, FEATURE_STACKS, "containers").await?;
        let id = machine.to_string();
        self.db()
            .call(move |db| crate::stacks::store::get(db, &id))
            .await
            .map_err(|_| Answer::NoAnswer)?
            .ok_or(Answer::NoAnswer)
    }

    /// The text of one stack's files, for the admin who asked; never stored.
    pub async fn stack_files(
        &self,
        machine: &str,
        place: &StackPlace,
    ) -> Result<Vec<StackFile>, Answer> {
        self.checked(machine, FEATURE_STACKS, "stack_read").await?;
        let place = place.clone();
        let reply = self
            .ask_reply_within(machine, super::live::ANSWER_SECONDS, |id| {
                ToGhostship::StackRead(ghostship_proto::stacks::StackReadRequest {
                    id,
                    at: crate::web::now(),
                    place,
                })
            })
            .await?;
        match reply {
            Reply::StackFilePages(pages) => Ok(pages
                .into_iter()
                .flat_map(|page| page.files)
                .take(ghostship_proto::stacks::MAX_STACK_FILES)
                .collect()),
            other => Err(unexpected(other)),
        }
    }

    /// Writes a stack's files (and deploys them when asked). Up to five
    /// minutes. The files written are marked known for host watch, and the
    /// stored list takes the stack as it is now.
    pub async fn stack_write(
        &self,
        machine: &str,
        request: StackWrite,
        by: Option<i64>,
    ) -> Result<StackDone, Answer> {
        self.checked(machine, FEATURE_STACK_FILES, "stack_write")
            .await?;
        let place = request.place.clone();
        let wait = stack_wait(request.deploy);
        let reply = self
            .ask_reply_within(machine, wait, |id| {
                ToGhostship::StackWrite(ghostship_proto::stacks::StackWriteRequest {
                    id,
                    at: crate::web::now(),
                    place: request.place,
                    files: request.files,
                    remove: request.remove,
                    expect: request.expect,
                    deploy: request.deploy,
                    put_back_on_failure: request.put_back_on_failure,
                })
            })
            .await?;
        self.stack_answer(machine, &place, reply, by).await
    }

    /// Deploys, starts, stops, restarts, undoes or removes a stack.
    pub async fn stack_act(
        &self,
        machine: &str,
        place: &StackPlace,
        action: StackAction,
        expect: Vec<StackFileMark>,
        by: Option<i64>,
    ) -> Result<StackDone, Answer> {
        self.checked(machine, FEATURE_STACK_FILES, "stack_write")
            .await?;
        let asked = place.clone();
        let wait = stack_wait(action.may_download());
        let reply = self
            .ask_reply_within(machine, wait, |id| {
                ToGhostship::StackAct(ghostship_proto::stacks::StackActRequest {
                    id,
                    at: crate::web::now(),
                    place: asked,
                    action,
                    expect,
                })
            })
            .await?;
        self.stack_answer(machine, place, reply, by).await
    }

    async fn stack_answer(
        &self,
        machine: &str,
        place: &StackPlace,
        reply: Reply,
        by: Option<i64>,
    ) -> Result<StackDone, Answer> {
        let Reply::StackDone(done) = reply else {
            return Err(unexpected(reply));
        };
        let mut done = *done;
        older_dot_env(place.kind, &mut done);
        let (id, place, kept) = (machine.to_string(), place.clone(), done.clone());
        let now = crate::web::now();
        let stored = self
            .db()
            .call(move |db| {
                super::hostwatch::mark_written(db, &id, &kept.watched, by, now)?;
                // Removed (no summary and it went well): it leaves the list.
                if kept.summary.is_some() || kept.ok {
                    crate::stacks::store::replace_one(db, &id, &place, kept.summary.as_ref())?;
                }
                crate::stacks::store::note_result(db, &id, &place, &kept.message, now)
            })
            .await;
        if let Err(error) = stored {
            eprintln!("A stack's answer couldn't be kept: {error}");
        }
        Ok(done)
    }

    /// Makes an empty pod through the engine (C5 Task 2b).
    pub async fn pod_create(
        &self,
        machine: &str,
        name: &str,
        ports: Vec<ghostship_proto::podman::PodPort>,
    ) -> Answer {
        for word in ["pods", "create"] {
            if let Err(refused) = self
                .checked(machine, ghostship_proto::podman::FEATURE_POD_CREATE, word)
                .await
            {
                return refused;
            }
        }
        let name = name.to_string();
        let reply = self
            .ask_reply_within(machine, super::live::ANSWER_SECONDS * 3, |id| {
                ToGhostship::PodCreate(ghostship_proto::podman::PodCreateRequest {
                    id,
                    at: crate::web::now(),
                    name,
                    ports,
                })
            })
            .await;
        match reply {
            Ok(Reply::Result(true, said)) => Answer::Done(said),
            Ok(Reply::Result(false, why)) => Answer::Refused(why),
            Ok(_) => Answer::NoAnswer,
            Err(answer) => answer,
        }
    }

    /// Starts, stops, restarts or removes a pod.
    pub async fn pod_action(&self, machine: &str, pod: &str, action: PodAction) -> Answer {
        for word in ["pods", action.word()] {
            if let Err(refused) = self.checked(machine, FEATURE_PODS, word).await {
                return refused;
            }
        }
        let pod = pod.to_string();
        let reply = self
            .ask_reply_within(machine, super::live::ANSWER_SECONDS * 3, |id| {
                ToGhostship::PodAction(ghostship_proto::podman::PodActionRequest {
                    id,
                    at: crate::web::now(),
                    pod,
                    action,
                })
            })
            .await;
        match reply {
            Ok(Reply::Result(true, said)) => Answer::Done(said),
            Ok(Reply::Result(false, why)) => Answer::Refused(why),
            Ok(_) => Answer::NoAnswer,
            Err(answer) => answer,
        }
    }
}

#[cfg(test)]
#[path = "asks_tests.rs"]
mod tests;

/// C2 task 12: update checks and registry logins.
impl Hub {
    /// Asks the machine to check for newer images now (Ghostship refuses
    /// one sooner than ten minutes after the last); the report follows.
    pub async fn check_updates(&self, machine: &str) -> Answer {
        use ghostship_proto::updates::{FEATURE_UPDATE_CHECK, UpdateCheckRequest};
        if let Err(refused) = self.checked(machine, FEATURE_UPDATE_CHECK, "update").await {
            return refused;
        }
        self.ask(machine, |id| {
            ToGhostship::CheckUpdates(UpdateCheckRequest {
                id,
                at: crate::web::now(),
            })
        })
        .await
    }

    /// Asks the machine to read its containers again now, and to say why if
    /// it can't (#520). Only a Ghostship that lists the feature is asked.
    pub async fn check_containers(&self, machine: &str) -> Answer {
        use ghostship_proto::trouble::{ContainersNowRequest, FEATURE_CONTAINERS_NOW};
        if let Err(refused) = self
            .checked(machine, FEATURE_CONTAINERS_NOW, "containers")
            .await
        {
            return refused;
        }
        self.ask(machine, |id| {
            ToGhostship::ContainersNow(ContainersNowRequest {
                id,
                at: crate::web::now(),
            })
        })
        .await
    }

    /// Unlocks with the code (if given), then sends a login to be checked
    /// against the registry and kept on the machine. The password goes into
    /// the sealed request and nowhere else: not kept, not logged.
    pub async fn registry_login(
        &self,
        machine: &str,
        code: Option<&str>,
        registry: String,
        username: String,
        password: String,
    ) -> Answer {
        use ghostship_proto::registries::{FEATURE_REGISTRIES, RegistryLoginRequest};
        if let Err(refused) = self
            .checked(machine, FEATURE_REGISTRIES, "registries")
            .await
        {
            return refused;
        }
        if let Err(refused) = self.unlock(machine, code).await {
            return refused;
        }
        let reply = self
            .ask_reply_within(machine, super::live::ANSWER_SECONDS * 3, |id| {
                ToGhostship::RegistryLogin(RegistryLoginRequest {
                    id,
                    at: crate::web::now(),
                    registry,
                    username,
                    password,
                })
            })
            .await;
        match reply {
            Ok(Reply::Result(true, said)) => Answer::Done(said),
            Ok(Reply::Result(false, why)) => Answer::Refused(why),
            Ok(_) => Answer::NoAnswer,
            Err(answer) => answer,
        }
    }

    /// Unlocks with the code (if given), then forgets a login added here.
    pub async fn registry_forget(
        &self,
        machine: &str,
        code: Option<&str>,
        registry: String,
    ) -> Answer {
        use ghostship_proto::registries::{FEATURE_REGISTRIES, RegistryForgetRequest};
        if let Err(refused) = self
            .checked(machine, FEATURE_REGISTRIES, "registries")
            .await
        {
            return refused;
        }
        if let Err(refused) = self.unlock(machine, code).await {
            return refused;
        }
        self.ask(machine, |id| {
            ToGhostship::RegistryForget(RegistryForgetRequest {
                id,
                at: crate::web::now(),
                registry,
            })
        })
        .await
    }
}
