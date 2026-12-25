//! The consoles open through this Bottleship (C5 Task 8, decision 1).
//!
//! - A console starts from a form (two-step, password confirmed): that
//!   form gives a ticket good for one use within a minute, for that admin,
//!   machine and container only; the browser's WebSocket hands it back.
//! - One console per admin per container.
//! - What Ghostship sends for a console is only taken from the machine it
//!   was opened on, and goes to that console's browser alone. Nothing
//!   typed or shown is logged or kept.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ghostship_proto::terminal::{MAX_CHUNK, TerminalKind, decode};
use tokio::sync::mpsc;

use crate::auth::AccountId;

/// How long a console's ticket lasts.
pub const TICKET_SECONDS: u64 = 60;
/// Most tickets waiting at once (old ones are dropped first).
const MAX_TICKETS: usize = 64;

/// What the form asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub account: AccountId,
    pub machine: String,
    pub container: String,
    pub kind: TerminalKind,
    pub command: Vec<String>,
    pub user: String,
}

/// What reaches a console's browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Output(Vec<u8>),
    Closed(String),
}

struct Open {
    machine: String,
    account: AccountId,
    container: String,
    tell: mpsc::Sender<Event>,
}

static TICKETS: Mutex<Option<HashMap<String, (Asked, Instant)>>> = Mutex::new(None);
static OPEN: Mutex<Option<HashMap<String, Open>>> = Mutex::new(None);

fn tickets<T>(work: impl FnOnce(&mut HashMap<String, (Asked, Instant)>) -> T) -> T {
    let mut held = TICKETS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    work(held.get_or_insert_with(HashMap::new))
}

fn open<T>(work: impl FnOnce(&mut HashMap<String, Open>) -> T) -> T {
    let mut held = OPEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    work(held.get_or_insert_with(HashMap::new))
}

fn random_name() -> Option<String> {
    let bytes = crate::auth::random_bytes::<16>().ok()?;
    Some(crate::auth::hex(&bytes))
}

/// A ticket for the form's answer, or `None` if no randomness.
pub fn issue(asked: Asked) -> Option<String> {
    let ticket = crate::auth::new_token().ok()?;
    let now = Instant::now();
    tickets(|held| {
        held.retain(|_, (_, made)| now.duration_since(*made) < Duration::from_secs(TICKET_SECONDS));
        if held.len() >= MAX_TICKETS
            && let Some(oldest) = held
                .iter()
                .min_by_key(|(_, (_, made))| *made)
                .map(|(key, _)| key.clone())
        {
            held.remove(&oldest);
        }
        held.insert(ticket.clone(), (asked, now));
    });
    Some(ticket)
}

/// The ticket's request, once, for the admin it was made for, in time.
pub fn take(ticket: &str, account: AccountId) -> Option<Asked> {
    take_at(ticket, account, Instant::now())
}

fn take_at(ticket: &str, account: AccountId, now: Instant) -> Option<Asked> {
    let (asked, made) = tickets(|held| held.remove(ticket))?;
    (asked.account == account
        && now.saturating_duration_since(made) < Duration::from_secs(TICKET_SECONDS))
    .then_some(asked)
}

/// A place for a console: its name and where its events arrive. `Err`
/// when this admin already has one open on this container.
pub fn claim(asked: &Asked) -> Result<(String, mpsc::Receiver<Event>), Claim> {
    let session = random_name().ok_or(Claim::NoRandom)?;
    let (tell, events) = mpsc::channel(64);
    open(|held| {
        let already = held.values().any(|console| {
            console.account == asked.account
                && console.machine == asked.machine
                && console.container == asked.container
        });
        if already {
            return Err(Claim::AlreadyOpen);
        }
        held.insert(
            session.clone(),
            Open {
                machine: asked.machine.clone(),
                account: asked.account,
                container: asked.container.clone(),
                tell,
            },
        );
        Ok(())
    })?;
    Ok((session, events))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
    AlreadyOpen,
    NoRandom,
}

pub fn release(session: &str) {
    open(|held| held.remove(session));
}

/// Output from a machine: only for a console opened on that machine.
pub fn output(machine: &str, session: &str, data: &str) {
    let Some(bytes) = decode(data, MAX_CHUNK) else {
        return;
    };
    let tell = open(|held| {
        held.get(session)
            .filter(|console| console.machine == machine)
            .map(|console| console.tell.clone())
    });
    // A browser that can't keep up misses output rather than holding the
    // machine's link.
    if let Some(tell) = tell {
        let _ = tell.try_send(Event::Output(bytes));
    }
}

/// A console ended on the machine.
pub fn closed(machine: &str, session: &str, why: &str) {
    let tell = open(|held| {
        held.get(session)
            .filter(|console| console.machine == machine)
            .map(|console| console.tell.clone())
    });
    if let Some(tell) = tell {
        let _ = tell.try_send(Event::Closed(why.chars().take(200).collect()));
    }
}

#[cfg(test)]
#[path = "consoles_tests.rs"]
mod tests;
