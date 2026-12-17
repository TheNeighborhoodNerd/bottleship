//! A container's console (C5 Task 8): an engine exec with a terminal, or an
//! attach to the container's own, relayed in pages. Checked here again:
//! the machine-only `console`, `ghostship.deny`, and a protected container
//! (refused unless its `ghostship.allow` lists `console`). Nothing typed or
//! shown is logged; only that it opened and closed, by the caller.

use std::pin::Pin;
use std::time::{Duration, Instant};

use bollard::Docker;
use bollard::container::LogOutput;
use bollard::exec::{StartExecOptions, StartExecResults};
use bollard::models::ExecConfig;
use bollard::query_parameters::{
    AttachContainerOptions, ResizeContainerTTYOptions, ResizeExecOptions,
};
use futures_util::{Stream, StreamExt};
use ghostship_proto::terminal::{
    IDLE_SECONDS, MAX_CHUNK, TerminalKind, TerminalOpen, WORD, problem, size,
};
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::containers::{Target, is_protected};
use crate::inspect::label_lists;

/// Keys that leave an attached container running (the engines' own).
const DETACH_KEYS: &str = "ctrl-p,ctrl-q";

/// What the caller sends an open console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    Input(Vec<u8>),
    Resize(u16, u16),
    Close,
}

/// How a console is resized.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Resizer {
    Exec(String),
    Attach(String),
}

/// An open console, before its relay starts.
pub struct Started {
    output: Pin<Box<dyn Stream<Item = Result<LogOutput, bollard::errors::Error>> + Send>>,
    input: Pin<Box<dyn AsyncWrite + Send>>,
    resizer: Resizer,
}

pub fn refusal(target: &Target, allowed: &[String], own_id: &str) -> Option<String> {
    if !allowed.iter().any(|given| given == WORD) {
        return Some(format!("this machine doesn't allow \"{WORD}\""));
    }
    if label_lists(target, "ghostship.deny", WORD) {
        return Some(format!(
            "{}'s label ghostship.deny refuses \"{WORD}\"",
            target.name
        ));
    }
    if is_protected(target, own_id) && !label_lists(target, "ghostship.allow", WORD) {
        return Some(format!("{} is protected", target.name));
    }
    None
}

/// Open it: an exec with a terminal, or an attach.
pub async fn start(
    docker: &Docker,
    target: &Target,
    open: &TerminalOpen,
) -> Result<Started, String> {
    if let Some(why) = problem(open) {
        return Err(why.to_string());
    }
    let (rows, cols) = size(open.rows, open.cols);
    match open.kind {
        TerminalKind::Exec => {
            let config = ExecConfig {
                attach_stdin: Some(true),
                attach_stdout: Some(true),
                attach_stderr: Some(true),
                tty: Some(true),
                console_size: Some(vec![usize::from(rows), usize::from(cols)]),
                detach_keys: Some(DETACH_KEYS.to_string()),
                cmd: Some(open.command.clone()),
                user: (!open.user.is_empty()).then(|| open.user.clone()),
                ..ExecConfig::default()
            };
            let made = docker
                .create_exec(&target.id, config)
                .await
                .map_err(|error| format!("can't start a command in {}: {error}", target.name))?;
            let started = docker
                .start_exec(
                    &made.id,
                    Some(StartExecOptions {
                        detach: false,
                        tty: true,
                        output_capacity: Some(MAX_CHUNK),
                    }),
                )
                .await
                .map_err(|error| format!("can't start a command in {}: {error}", target.name))?;
            match started {
                StartExecResults::Attached { output, input } => Ok(Started {
                    output,
                    input,
                    resizer: Resizer::Exec(made.id),
                }),
                StartExecResults::Detached => Err(format!(
                    "{} didn't give the command a terminal",
                    target.name
                )),
            }
        }
        TerminalKind::Attach => {
            let attached = docker
                .attach_container(
                    &target.id,
                    Some(AttachContainerOptions {
                        detach_keys: Some(DETACH_KEYS.to_string()),
                        logs: false,
                        stream: true,
                        stdin: true,
                        stdout: true,
                        stderr: true,
                    }),
                )
                .await
                .map_err(|error| format!("can't attach to {}: {error}", target.name))?;
            let started = Started {
                output: attached.output,
                input: attached.input,
                resizer: Resizer::Attach(target.id.clone()),
            };
            resize(docker, &started.resizer, rows, cols).await;
            Ok(started)
        }
    }
}

async fn resize(docker: &Docker, resizer: &Resizer, rows: u16, cols: u16) {
    let (rows, cols) = size(rows, cols);
    let (h, w) = (i32::from(rows), i32::from(cols));
    // A size the engine refuses leaves the old one: nothing to report.
    let _ = match resizer {
        Resizer::Exec(id) => docker.resize_exec(id, ResizeExecOptions { h, w }).await,
        Resizer::Attach(id) => {
            docker
                .resize_container_tty(id, ResizeContainerTTYOptions { h, w })
                .await
        }
    };
}

/// Relay until it ends; returns why it ended. Output goes to `out` in
/// pages of at most [`MAX_CHUNK`]; when `out` is gone, so is the console.
pub async fn relay(
    docker: Docker,
    started: Started,
    mut controls: mpsc::Receiver<Control>,
    out: mpsc::Sender<Vec<u8>>,
) -> String {
    let Started {
        mut output,
        mut input,
        resizer,
    } = started;
    let mut last = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            shown = output.next() => match shown {
                Some(Ok(page)) => {
                    let bytes = page.into_bytes();
                    for chunk in bytes.chunks(MAX_CHUNK) {
                        if out.send(chunk.to_vec()).await.is_err() {
                            return "closed".to_string();
                        }
                    }
                }
                Some(Err(error)) => return format!("the engine ended it: {error}"),
                None => return "it ended".to_string(),
            },
            control = controls.recv() => match control {
                Some(Control::Input(bytes)) => {
                    last = Instant::now();
                    if input.write_all(&bytes).await.is_err() || input.flush().await.is_err() {
                        return "it stopped taking input".to_string();
                    }
                }
                Some(Control::Resize(rows, cols)) => resize(&docker, &resizer, rows, cols).await,
                Some(Control::Close) | None => {
                    let _ = input.shutdown().await;
                    return "closed".to_string();
                }
            },
            _ = tick.tick() => {
                if idle_for(last, Instant::now()) {
                    let _ = input.shutdown().await;
                    return "closed after 15 minutes without typing".to_string();
                }
            }
        }
    }
}

fn idle_for(last: Instant, now: Instant) -> bool {
    now.saturating_duration_since(last) >= Duration::from_secs(IDLE_SECONDS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(labels: &[(&str, &str)]) -> Target {
        Target {
            id: "0123456789abcdef".into(),
            name: "web".into(),
            images: vec!["example.com/web:1".into()],
            labels: labels
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| (*w).to_string()).collect()
    }

    #[test]
    fn console_needs_the_machine_only_word() {
        let plain = target(&[]);
        assert!(refusal(&plain, &words(&["containers", "inspect"]), "").is_some());
        assert_eq!(refusal(&plain, &words(&["console"]), ""), None);
        let denied = target(&[("ghostship.deny", "console")]);
        assert!(refusal(&denied, &words(&["console"]), "").is_some());
    }

    #[test]
    fn protected_containers_need_their_own_allow() {
        let own = target(&[]);
        assert!(refusal(&own, &words(&["console"]), "0123456789abcdef").is_some());
        let allowed = target(&[("ghostship.allow", "console")]);
        assert_eq!(
            refusal(&allowed, &words(&["console"]), "0123456789abcdef"),
            None
        );
    }

    #[test]
    fn idle_console_closes_after_15_minutes() {
        let start = Instant::now();
        assert!(!idle_for(
            start,
            start + Duration::from_secs(IDLE_SECONDS - 1)
        ));
        assert!(idle_for(start, start + Duration::from_secs(IDLE_SECONDS)));
    }
}
