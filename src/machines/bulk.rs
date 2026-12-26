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

use super::live::{Answer, Hub};
use super::words;
use crate::auth::{AdminSession, Event, record_admin_change};
use crate::db::Db;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub token: String,
    pub action: ContainerAction,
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
    if let Some(run) = runs().get_mut(token)
        && let Some(item) = run.items.get_mut(index)
    {
        item.2 = state;
    }
}

fn named(token: &str, machine: &str, name: &str) {
    if let Some(run) = runs().get_mut(token) {
        run.names.insert(machine.to_string(), name.to_string());
    }
}

/// The run under `token`, if it is still kept.
pub fn get(token: &str, now: i64) -> Option<Run> {
    let mut runs = runs();
    runs.retain(|_, run| now - run.started < RUN_KEPT_SECONDS && run.started <= now + 60);
    runs.get(token).cloned()
}

/// What one machine's part of a run checks before sending: the machine
/// exists, is paired and allows the action's word.
fn refusal(machine: Option<&super::Machine>, action: ContainerAction) -> Option<String> {
    match machine {
        None => Some(words::NOT_CONNECTED.to_string()),
        Some(machine) if !machine.paired => Some(words::NOT_CONNECTED.to_string()),
        Some(machine) if !machine.can_act(action) => Some(words::not_allowed(action.allow_word())),
        Some(_) => None,
    }
}

/// Starts a run in a task of its own; the token for its page. `None` when
/// too many runs are kept already.
pub fn start(
    hub: Hub,
    db: Db,
    admin: AdminSession,
    from: IpAddr,
    action: ContainerAction,
    picks: Vec<Pick>,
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
                action,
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
                one_machine(&hub, &db, &admin, from, action, &token, &machine, list).await;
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

#[allow(clippy::too_many_arguments)]
async fn one_machine(
    hub: &Hub,
    db: &Db,
    admin: &AdminSession,
    from: IpAddr,
    action: ContainerAction,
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
        if let Some(why) = refusal(found.as_ref(), action) {
            set(token, index, ItemState::Refused(why));
            continue;
        }
        let name = found.map(|m| m.name).unwrap_or_default();
        set(token, index, ItemState::Working);
        let came = hub.act_and_wait(machine, action, &container).await;
        let what = words::outcome_log(&words::action_log(action.word(), &container), &came);
        let (admin, at) = (admin.clone(), crate::web::now());
        let logged = db
            .call(move |db| {
                record_admin_change(
                    db,
                    at,
                    &admin,
                    Event::SettingChanged,
                    words::LOG_SUBJECT,
                    Some((&name, &what)),
                    from,
                )
            })
            .await;
        if let Err(error) = logged {
            crate::web::log_problem(&crate::auth::AuthError::Db(error));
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
