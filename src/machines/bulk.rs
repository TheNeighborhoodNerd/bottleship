//! Several containers, one action (containers C2 task 13, spec 4.3).
//!
//! A run: machines side by side (at most [`MACHINES_AT_ONCE`]), and on one
//! machine one container after another. An update waits for its outcome
//! before the next, because Ghostship does one update at a time. (Portainer
//! fires every request from the browser at once, in no order, and stops when
//! the tab closes; this run goes on without the page.) Each item is checked
//! as the single action is, and logged in Activity as it is. Runs live in
//! memory for an hour: the page is only useful while one runs, and every
//! action is in Activity anyway.

use std::borrow::Cow;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use ghostship_proto::ContainerAction;
use ghostship_proto::progress::FEATURE_UPDATE_PROGRESS;
use ghostship_proto::stacks::{StackAction, StackDone, StackFileMark, StackPlace};

use super::asks::StackWrite;
use super::live::{Answer, Hub};
use super::progress::{self, Seen};
use super::words;
use crate::auth::{AdminSession, Event, record_admin_change};
use crate::db::Db;
use crate::stacks::store::Source;

pub const MAX_PICKS: usize = 50;
pub const MACHINES_AT_ONCE: usize = 4;
pub const RUN_KEPT_SECONDS: i64 = 3600;
/// The most runs kept at once (each is small; this only bounds memory).
const MAX_RUNS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkRefused {
    None,
    TooMany,
}

/// Picks as the form sends them, `<machine id>/<container>`: names checked,
/// duplicates removed, order kept.
pub fn parse_picks(values: &[&str]) -> Result<Vec<(String, String)>, BulkRefused> {
    let mut picks: Vec<(String, String)> = Vec::new();
    for value in values {
        let Some((machine, container)) = value.split_once('/') else {
            continue;
        };
        let machine_ok = !machine.is_empty()
            && machine.len() <= 64
            && machine
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !machine_ok || !words::container_name_ok(container) {
            continue;
        }
        let pick = (machine.to_string(), container.to_string());
        if !picks.contains(&pick) {
            picks.push(pick);
        }
        if picks.len() > MAX_PICKS {
            return Err(BulkRefused::TooMany);
        }
    }
    if picks.is_empty() {
        return Err(BulkRefused::None);
    }
    Ok(picks)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemState {
    Waiting,
    Working,
    Done(String),
    Refused(String),
    NoAnswer,
}

impl ItemState {
    pub fn finished(&self) -> bool {
        !matches!(self, ItemState::Waiting | ItemState::Working)
    }
}

/// One pick, and the reason it is refused before anything is sent (the
/// Co-Admin rule, checked by the page that knows who asks).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub machine: String,
    pub container: String,
    pub refused: Option<String>,
}

/// What a run does to each of its items.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    Act(ContainerAction),
    /// Make the container again from its own settings.
    Recreate {
        pull: bool,
    },
    /// Deploy one compose or quadlet stack (the run's only item).
    Deploy(Box<Deploy>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Deploy {
    pub place: StackPlace,
    /// The stack's name as pages show it, and what Activity calls the action.
    pub shown: String,
    pub word: &'static str,
    pub expect: Vec<StackFileMark>,
    pub by: Option<i64>,
    /// The editor's "save and deploy": the write that deploys, in place of
    /// a Deploy of the files as they are.
    pub save: Option<Box<Save>>,
}

/// A stack write the page has checked, and what goes with it.
#[derive(Debug, Clone, PartialEq)]
pub struct Save {
    pub request: StackWrite,
    /// A converted project's old containers, stopped first.
    pub stop_first: Vec<String>,
    pub source: Source,
    pub template: Option<String>,
    /// The changed and removed files, for Activity.
    pub names: Vec<String>,
}

/// Stops what must stop, writes (and deploys) and notes the stack. `Err`:
/// a container wouldn't stop, so nothing was written.
pub async fn save(
    hub: &Hub,
    db: &Db,
    machine: &str,
    save: &Save,
    by: Option<i64>,
) -> Result<Result<StackDone, Answer>, String> {
    for container in &save.stop_first {
        if let Answer::Refused(why) = hub.act(machine, ContainerAction::Stop, container).await {
            return Err(why);
        }
    }
    let done = hub.stack_write(machine, save.request.clone(), by).await;
    if done.as_ref().is_ok_and(|done| done.ok) {
        let (id, place, source, template, now) = (
            machine.to_string(),
            save.request.place.clone(),
            save.source,
            save.template.clone(),
            crate::web::now(),
        );
        let noted = db
            .call(move |db| {
                crate::stacks::store::note(db, &id, &place, source, template.as_deref(), by, now)
            })
            .await;
        if let Err(error) = noted {
            crate::web::log_problem(&crate::auth::AuthError::Db(error));
        }
    }
    Ok(done)
}

impl Job {
    /// The action's word.
    pub fn word(&self) -> &'static str {
        match self {
            Job::Act(action) => action.word(),
            Job::Recreate { .. } => "recreate",
            Job::Deploy(_) => "deploy",
        }
    }

    /// The job as its run keeps it for the page: the task has the write.
    fn kept(&self) -> Job {
        let mut job = self.clone();
        if let Job::Deploy(deploy) = &mut job {
            deploy.save = None;
        }
        job
    }

    /// Whether the run's page shows each item's progress (#686).
    pub fn shows_progress(&self) -> bool {
        !matches!(self, Job::Act(action) if *action != ContainerAction::Update)
    }
}

/// What a run's page knows of one item beyond its state (#686).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Told {
    pub started: Option<i64>,
    pub ended: Option<i64>,
    /// The host's Ghostship is too old to say how it goes.
    pub silent: bool,
    /// The host said the update broke, or how it ended isn't known.
    pub by_hand: bool,
    /// The newest progress; the last one, once the item ended.
    pub seen: Option<Seen>,
    /// What compose or systemd printed (a stack).
    pub output: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub token: String,
    pub job: Job,
    /// As `items`, in order; may be shorter (nothing told yet).
    pub told: Vec<Told>,
    /// Where the run was started from, for a link back.
    pub back: Option<String>,
    /// Machine id, container, state; with the machine's name once known.
    pub items: Vec<(String, String, ItemState)>,
    pub names: HashMap<String, String>,
    pub started: i64,
}

impl Run {
    pub fn finished(&self) -> bool {
        self.items.iter().all(|(_, _, state)| state.finished())
    }
}

type Runs = HashMap<String, Run>;
static RUNS: std::sync::LazyLock<Mutex<Runs>> = std::sync::LazyLock::new(Mutex::default);

fn runs() -> std::sync::MutexGuard<'static, Runs> {
    RUNS.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn set(token: &str, index: usize, state: ItemState) {
    let now = crate::web::now();
    if let Some(run) = runs().get_mut(token) {
        if let Some(told) = run.told.get_mut(index) {
            if state == ItemState::Working {
                told.started = Some(now);
            } else if state.finished() && told.started.is_some() {
                told.ended = Some(now);
            }
        }
        if let Some(item) = run.items.get_mut(index) {
            item.2 = state;
        }
    }
}

fn tell(token: &str, index: usize, change: impl FnOnce(&mut Told)) {
    if let Some(run) = runs().get_mut(token)
        && let Some(told) = run.told.get_mut(index)
    {
        change(told);
    }
}

fn named(token: &str, machine: &str, name: &str) {
    if let Some(run) = runs().get_mut(token) {
        run.names.insert(machine.to_string(), name.to_string());
    }
}

/// The run under `token`, if it is still kept.
pub fn get(token: &str, now: i64) -> Option<Run> {
    let mut run = {
        let mut runs = runs();
        runs.retain(|_, run| now - run.started < RUN_KEPT_SECONDS && run.started <= now + 60);
        runs.get(token).cloned()
    }?;
    // The ones working now, as last heard of.
    let stack = matches!(run.job, Job::Deploy(_));
    for ((machine, name, state), told) in run.items.iter().zip(&mut run.told) {
        if *state == ItemState::Working {
            told.seen = progress::seen(machine, name, stack);
        }
    }
    Some(run)
}

/// What one machine's part of a run checks before sending: the machine
/// exists, is paired and allows the action's word.
fn refusal(machine: Option<&super::Machine>, job: &Job) -> Option<String> {
    match machine {
        None => Some(words::NOT_CONNECTED.to_string()),
        Some(machine) if !machine.paired => Some(words::NOT_CONNECTED.to_string()),
        // A Recreate and a stack's Deploy are checked as they are asked.
        Some(machine) => match job {
            Job::Act(action) if !machine.can_act(*action) => {
                Some(words::not_allowed(action.allow_word()))
            }
            _ => None,
        },
    }
}

/// Starts a run in a task of its own; the token for its page. `None` when
/// too many runs are kept already.
pub fn start(
    hub: Hub,
    db: Db,
    admin: AdminSession,
    from: IpAddr,
    job: Job,
    picks: Vec<Pick>,
    back: Option<String>,
) -> Option<String> {
    let token = crate::auth::new_token().ok()?;
    let now = crate::web::now();
    {
        let mut kept = runs();
        kept.retain(|_, run| now - run.started < RUN_KEPT_SECONDS);
        if kept.len() >= MAX_RUNS {
            return None;
        }
        let items = picks
            .iter()
            .map(|pick| {
                let state = match &pick.refused {
                    Some(why) => ItemState::Refused(why.clone()),
                    None => ItemState::Waiting,
                };
                (pick.machine.clone(), pick.container.clone(), state)
            })
            .collect();
        kept.insert(
            token.clone(),
            Run {
                token: token.clone(),
                job: job.kept(),
                told: vec![Told::default(); picks.len()],
                back,
                items,
                names: HashMap::new(),
                started: now,
            },
        );
    }
    // Each machine's picks in order, with their place in the run.
    let mut by_machine: Vec<(String, Vec<(usize, String)>)> = Vec::new();
    for (index, pick) in picks.into_iter().enumerate() {
        if pick.refused.is_some() {
            continue;
        }
        match by_machine
            .iter_mut()
            .find(|(machine, _)| *machine == pick.machine)
        {
            Some((_, list)) => list.push((index, pick.container)),
            None => by_machine.push((pick.machine, vec![(index, pick.container)])),
        }
    }
    let at_once = Arc::new(tokio::sync::Semaphore::new(MACHINES_AT_ONCE));
    let run_token = token.clone();
    tokio::spawn(async move {
        let mut machines = Vec::new();
        for (machine, list) in by_machine {
            let job = job.clone();
            let (hub, db, admin, at_once, token) = (
                hub.clone(),
                db.clone(),
                admin.clone(),
                at_once.clone(),
                run_token.clone(),
            );
            machines.push(tokio::spawn(async move {
                let Ok(_turn) = at_once.acquire_owned().await else {
                    return;
                };
                one_machine(&hub, &db, &admin, from, &job, &token, &machine, list).await;
            }));
        }
        for machine in machines {
            let _ = machine.await;
        }
    });
    Some(token)
}

/// The most of a host's message a row shows before the rest folds away.
const BRIEF: usize = 160;

/// What a row says of a host's message (#684): a short one whole, and of a
/// long one its start, up to the first ": " where that says enough, or else
/// cut between words.
pub fn brief(said: &str) -> Cow<'_, str> {
    // A refusal Bottleship knows is said in its own words (#683).
    if let Some(plain) = words::short_reason(said) {
        return plain.into();
    }
    if said.chars().count() <= BRIEF {
        return said.into();
    }
    if let Some((head, _)) = said.split_once(": ")
        && (24..=BRIEF).contains(&head.chars().count())
    {
        return head.into();
    }
    let start: String = said.chars().take(BRIEF).collect();
    let whole = start
        .rsplit_once(' ')
        .map_or(start.as_str(), |(whole, _)| whole);
    [whole, "…"].concat().into()
}

/// Whether the run was started from one container's own button or form.
/// Every run has a way back, so it is told by where that leads.
fn single_from_a_page(token: &str) -> bool {
    runs().get(token).is_some_and(|run| {
        run.items.len() == 1 && run.back.as_deref().is_some_and(to_one_container)
    })
}

/// A container's own page, or its host's settings page: not a list that
/// containers are ticked in.
fn to_one_container(back: &str) -> bool {
    use crate::web::pages::common::{ADMIN_MACHINE, CONTAINERS_ONE};
    let path = back.split('?').next().unwrap_or("");
    path == CONTAINERS_ONE || path == ADMIN_MACHINE
}

/// One line in Activity.
async fn record(
    db: &Db,
    admin: &AdminSession,
    from: IpAddr,
    host: &str,
    subject: &'static str,
    what: String,
) {
    let (admin, host, at) = (admin.clone(), host.to_string(), crate::web::now());
    let logged = db
        .call(move |db| {
            record_admin_change(
                db,
                at,
                &admin,
                Event::SettingChanged,
                subject,
                Some((&host, &what)),
                from,
            )
        })
        .await;
    if let Err(error) = logged {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
}

#[allow(clippy::too_many_arguments)]
async fn one_machine(
    hub: &Hub,
    db: &Db,
    admin: &AdminSession,
    from: IpAddr,
    job: &Job,
    token: &str,
    machine: &str,
    list: Vec<(usize, String)>,
) {
    for (index, container) in list {
        // Read again before each one: the machine may have changed.
        let lookup = machine.to_string();
        let found = db
            .read(move |db| super::get(db, &lookup))
            .await
            .ok()
            .flatten();
        if let Some(found) = &found {
            named(token, machine, &found.name);
        }
        if let Some(why) = refusal(found.as_ref(), job) {
            set(token, index, ItemState::Refused(why));
            continue;
        }
        let silent = !found.as_ref().is_some_and(|machine| {
            machine
                .features
                .iter()
                .any(|word| word == FEATURE_UPDATE_PROGRESS)
        });
        let name = found.map(|m| m.name).unwrap_or_default();
        let shows = job.shows_progress();
        let stack = matches!(job, Job::Deploy(_));
        if shows {
            tell(token, index, |told| told.silent = silent);
            progress::expect(machine, &container, stack);
        }
        set(token, index, ItemState::Working);
        // One started from a container's own button: who asked is written as
        // soon as the host accepts, as it always was.
        let single = single_from_a_page(token);
        let mut by_hand = false;
        let (came, what) = match job {
            Job::Act(ContainerAction::Update) if single => {
                let (answer, waiting) = hub.update_started(machine, &container).await;
                let what = words::outcome_log(
                    &words::action_log(ContainerAction::Update.word(), &container),
                    &answer,
                );
                record(db, admin, from, &name, words::LOG_SUBJECT, what).await;
                let (came, look) = hub.outcome_told(answer, waiting).await;
                by_hand = look;
                (came, None)
            }
            Job::Act(action) => {
                let (came, look) = hub.act_and_wait_told(machine, *action, &container).await;
                by_hand = look;
                let what = words::outcome_log(&words::action_log(action.word(), &container), &came);
                (came, Some((words::LOG_SUBJECT, what)))
            }
            Job::Recreate { pull } => {
                let (answer, waiting) = hub.recreate_started(machine, &container, *pull).await;
                let what = words::outcome_log_with_reason(
                    &words::recreate_log(&container, *pull),
                    &answer,
                );
                record(db, admin, from, &name, words::LOG_SUBJECT, what).await;
                let (came, look) = hub.outcome_told(answer, waiting).await;
                by_hand = look;
                (came, None)
            }
            Job::Deploy(deploy) => {
                let done = match &deploy.save {
                    Some(write) => save(hub, db, machine, write, deploy.by)
                        .await
                        .unwrap_or_else(|why| Err(Answer::Refused(why))),
                    None => {
                        hub.stack_act(
                            machine,
                            &deploy.place,
                            StackAction::Deploy,
                            deploy.expect.clone(),
                            deploy.by,
                        )
                        .await
                    }
                };
                let (came, first) = match done {
                    Ok(done) => {
                        // The host's own first line, as Activity always had it.
                        let first = done.message.lines().next().unwrap_or("").to_string();
                        tell(token, index, |told| told.output = done.output);
                        let came = match done.ok {
                            true => Answer::Done(done.message),
                            false => Answer::Refused(done.message),
                        };
                        (came, first)
                    }
                    Err(answer) => {
                        let said = words::answer(&answer).1;
                        let first = said.lines().next().unwrap_or("").to_string();
                        (answer, first)
                    }
                };
                let what = match &deploy.save {
                    Some(write) => crate::stacks::words::log_write(
                        crate::stacks::words::LOG_WRITE_AND_DEPLOY,
                        &deploy.place.name,
                        &write.names,
                        &first,
                    ),
                    None => crate::stacks::words::log_action(deploy.word, &deploy.shown, &first),
                };
                (came, Some((crate::stacks::words::LOG_SUBJECT, what)))
            }
        };
        if shows {
            // Before the state changes, so the page never loses the last word.
            let seen = progress::finish(machine, &container, stack);
            tell(token, index, |told| told.seen = seen);
        }
        if let Some((subject, what)) = what {
            record(db, admin, from, &name, subject, what).await;
        }
        if by_hand {
            // Before the state, so the page never calls it "not updated".
            tell(token, index, |told| told.by_hand = true);
        }
        set(
            token,
            index,
            match came {
                Answer::Done(said) => ItemState::Done(said),
                Answer::Refused(why) => ItemState::Refused(why),
                Answer::NoAnswer => ItemState::NoAnswer,
                Answer::NotConnected => ItemState::Refused(words::NOT_CONNECTED.to_string()),
            },
        );
    }
}

#[cfg(test)]
#[path = "bulk_tests.rs"]
mod tests;
