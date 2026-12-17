//! The consoles open on this machine (C5 Task 8): at most
//! [`MAX_OPEN`] at once, each relayed until it ends, is closed, goes idle
//! for 15 minutes, or the link to Bottleship ends. Only that one opened or
//! closed is printed, never what was typed or shown.

use std::collections::HashMap;
use std::sync::Mutex;

use bollard::Docker;
use ghostship_engine::containers;
use ghostship_engine::terminal::{self, Control};
use ghostship_proto::FromGhostship;
use ghostship_proto::terminal::{
    MAX_INPUT, MAX_OPEN, TerminalClosed, TerminalInput, TerminalOpen, TerminalOutput, decode,
    encode, session_ok,
};
use tokio::sync::mpsc;

static OPEN: Mutex<Option<HashMap<String, mpsc::Sender<Control>>>> = Mutex::new(None);

fn with_open<T>(work: impl FnOnce(&mut HashMap<String, mpsc::Sender<Control>>) -> T) -> T {
    let mut open = OPEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    work(open.get_or_insert_with(HashMap::new))
}

/// Open one; answered once it is open. Its output and end are sent on
/// their own.
pub async fn open(
    docker: &Docker,
    allowed: &[String],
    own_id: &str,
    asked: TerminalOpen,
) -> Result<String, String> {
    if !session_ok(&asked.session) {
        return Err("that isn't a console's name".to_string());
    }
    let target = containers::find(docker, &asked.container).await?;
    if let Some(why) = terminal::refusal(&target, allowed, own_id) {
        return Err(why);
    }
    // Places are taken before the engine is asked, so two at once can't
    // both pass.
    let (controls_tx, controls_rx) = mpsc::channel(64);
    let taken = with_open(|open| {
        if open.contains_key(&asked.session) {
            return Err("that console is already open".to_string());
        }
        if open.len() >= MAX_OPEN {
            return Err(format!(
                "this machine already has {MAX_OPEN} consoles open: close one first"
            ));
        }
        open.insert(asked.session.clone(), controls_tx);
        Ok(())
    });
    taken?;
    let started = match terminal::start(docker, &target, &asked).await {
        Ok(started) => started,
        Err(why) => {
            with_open(|open| open.remove(&asked.session));
            return Err(why);
        }
    };
    eprintln!("console opened in {}", target.name);
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(32);
    let session = asked.session.clone();
    tokio::spawn(async move {
        while let Some(page) = out_rx.recv().await {
            let sent = crate::away::send_now(FromGhostship::TerminalOutput(TerminalOutput {
                session: session.clone(),
                data: encode(&page),
            }))
            .await;
            if !sent {
                break;
            }
        }
    });
    let (docker, session, name) = (docker.clone(), asked.session.clone(), target.name.clone());
    tokio::spawn(async move {
        let why = terminal::relay(docker, started, controls_rx, out_tx).await;
        with_open(|open| open.remove(&session));
        eprintln!("console in {name} {why}");
        crate::away::send_now(FromGhostship::TerminalClosed(TerminalClosed {
            session,
            why,
        }))
        .await;
    });
    Ok(format!("console open in {}", target.name))
}

fn control(session: &str, control: Control) {
    let sender = with_open(|open| open.get(session).cloned());
    // Full means the engine is behind: typing then waits for the next page.
    if let Some(sender) = sender {
        let _ = sender.try_send(control);
    }
}

/// Typing (never printed).
pub fn input(typed: &TerminalInput) {
    if let Some(bytes) = decode(&typed.data, MAX_INPUT) {
        control(&typed.session, Control::Input(bytes));
    }
}

pub fn resize(session: &str, rows: u16, cols: u16) {
    control(session, Control::Resize(rows, cols));
}

pub fn close(session: &str) {
    control(session, Control::Close);
}

/// The link ended: every console closes.
pub fn close_all() {
    let senders: Vec<_> = with_open(|open| open.drain().map(|(_, sender)| sender).collect());
    for sender in senders {
        let _ = sender.try_send(Control::Close);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_all_empties_the_list() {
        let (tx, mut rx) = mpsc::channel(1);
        with_open(|open| open.insert("0123456789abcdef0123456789abcdef".into(), tx));
        close_all();
        assert_eq!(with_open(|open| open.len()), 0);
        assert_eq!(rx.try_recv().ok(), Some(Control::Close));
    }
}
