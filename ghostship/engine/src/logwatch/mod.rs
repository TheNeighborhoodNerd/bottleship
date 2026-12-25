//! Log and event alert rules, applied on the machine (C6, from the Dozzle study). Bottleship
//! sends the rules ([`ghostship_proto::alerts::WatchRules`]); this follows the logs of the
//! containers they watch and the engine's events, and sends only what matched. Logs never
//! leave the machine otherwise.
//!
//! Log rules need `logs` allowed and obey each container's `ghostship.deny` label and the
//! protected containers' opt-in, exactly as reading logs does ([`crate::containers::logs_refusal`]).
//! Event and usage rules need `containers` allowed. Ghostship's own container is never watched.
//! Usage is sampled every five seconds, only for the containers a usage rule watches ([`usage`]).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use bollard::Docker;
use bollard::query_parameters::{
    EventsOptionsBuilder, ListContainersOptionsBuilder, LogsOptionsBuilder,
};
use futures_util::StreamExt;
use ghostship_proto::FromGhostship;
use ghostship_proto::alerts::group::{GROUP_GAP_NS, Grouper};
use ghostship_proto::alerts::watch::{Compiled, MAX_FOLLOWED};
use ghostship_proto::alerts::{
    Cooldowns, EventMatch, EventName, LogMatch, MAX_MATCHES_PER_MESSAGE, MetricMatch, Stream,
    Subject, WatchRules,
};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::containers::{Target, clean_line, logs_refusal, split_time};

mod usage;

/// How often the running containers are read again (new ones followed, gone ones let go).
const LOOK_EVERY: Duration = Duration::from_secs(15);
/// How long matches wait to be sent together.
const SEND_EVERY: Duration = Duration::from_secs(2);
/// Matches waiting to be sent; past this, new ones are dropped (counted, and said once).
const QUEUE: usize = 200;
/// Compose's project label, which Podman's compose sets too.
const STACK_LABEL: &str = "com.docker.compose.project";

enum Found {
    Log(LogMatch),
    Event(EventMatch),
    Metric(MetricMatch),
}

/// The rules running for this connection. Dropped (or replaced): everything stops.
pub struct Watching {
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for Watching {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// Starts applying `rules`; matches go to `out`. `None` when nothing is to be watched.
pub fn start(
    docker: Docker,
    rules: &WatchRules,
    allowed: &[String],
    own_id: String,
    out: mpsc::Sender<FromGhostship>,
) -> Option<Watching> {
    let compiled = Arc::new(Compiled::new(rules));
    let logs = compiled.has_log_rules() && allowed.iter().any(|word| word == "logs");
    let containers = allowed.iter().any(|word| word == "containers");
    let events = compiled.has_event_rules() && containers;
    let metrics = compiled.has_metric_rules() && containers;
    if !logs && !events && !metrics {
        return None;
    }
    let (found_tx, found_rx) = mpsc::channel::<Found>(QUEUE);
    let mut tasks = vec![tokio::spawn(send_batches(found_rx, out))];
    if logs {
        let allowed = allowed.to_vec();
        let (docker, compiled, found_tx, own_id) = (
            docker.clone(),
            Arc::clone(&compiled),
            found_tx.clone(),
            own_id.clone(),
        );
        tasks.push(tokio::spawn(follow_all(
            docker, compiled, allowed, own_id, found_tx,
        )));
    }
    if metrics {
        let (docker, compiled, found_tx, own_id) = (
            docker.clone(),
            Arc::clone(&compiled),
            found_tx.clone(),
            own_id.clone(),
        );
        tasks.push(tokio::spawn(usage::sample_usage(
            docker, compiled, own_id, found_tx,
        )));
    }
    if events {
        tasks.push(tokio::spawn(watch_events(
            docker, compiled, own_id, found_tx,
        )));
    }
    Some(Watching { tasks })
}

fn now_s() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// Sends what was found, a few messages at a time.
async fn send_batches(mut found: mpsc::Receiver<Found>, out: mpsc::Sender<FromGhostship>) {
    let mut logs = Vec::new();
    let mut events = Vec::new();
    let mut metrics = Vec::new();
    let mut tick = tokio::time::interval(SEND_EVERY);
    loop {
        tokio::select! {
            item = found.recv() => match item {
                Some(Found::Log(m)) if logs.len() < MAX_MATCHES_PER_MESSAGE => logs.push(m),
                Some(Found::Event(m)) if events.len() < MAX_MATCHES_PER_MESSAGE => events.push(m),
                Some(Found::Metric(m)) if metrics.len() < MAX_MATCHES_PER_MESSAGE => metrics.push(m),
                // More than one message's worth in two seconds: the rest are dropped (the
                // rules' cooldowns and Bottleship's hourly allowance would hold them anyway).
                Some(_) => {}
                None => return,
            },
            _ = tick.tick() => {
                if !logs.is_empty() && out.send(FromGhostship::LogMatches { matches: std::mem::take(&mut logs) }).await.is_err() {
                    return;
                }
                if !events.is_empty() && out.send(FromGhostship::EventMatches { matches: std::mem::take(&mut events) }).await.is_err() {
                    return;
                }
                if !metrics.is_empty() && out.send(FromGhostship::MetricMatches { matches: std::mem::take(&mut metrics) }).await.is_err() {
                    return;
                }
            }
        }
    }
}

struct Running {
    id: String,
    name: String,
    image: String,
    labels: Vec<(String, String)>,
}

impl Running {
    fn subject(&self) -> Subject<'_> {
        Subject {
            name: &self.name,
            image: &self.image,
            labels: &self.labels,
            stack: self
                .labels
                .iter()
                .find(|(key, _)| key == STACK_LABEL)
                .map(|(_, v)| v.as_str()),
            machine: "",
        }
    }

    fn target(&self) -> Target {
        Target {
            id: self.id.clone(),
            name: self.name.clone(),
            images: vec![self.image.clone()],
            labels: self.labels.iter().cloned().collect(),
        }
    }
}

async fn running(docker: &Docker) -> Result<Vec<Running>, String> {
    let options = ListContainersOptionsBuilder::default().all(false).build();
    let found = docker
        .list_containers(Some(options))
        .await
        .map_err(|error| error.to_string())?;
    Ok(found
        .into_iter()
        .filter_map(|summary| {
            Some(Running {
                id: summary.id?,
                name: summary
                    .names?
                    .into_iter()
                    .next()?
                    .trim_start_matches('/')
                    .to_owned(),
                image: summary.image.unwrap_or_default(),
                labels: summary.labels.unwrap_or_default().into_iter().collect(),
            })
        })
        .collect())
}

/// Follows the logs of every running container a rule watches (and may be read).
async fn follow_all(
    docker: Docker,
    compiled: Arc<Compiled>,
    allowed: Vec<String>,
    own_id: String,
    found: mpsc::Sender<Found>,
) {
    // Followers stop with this task (an aborted task's handles don't stop theirs).
    let mut followed = FollowGuard(HashMap::new());
    let cooldowns = Arc::new(std::sync::Mutex::new(Cooldowns::default()));
    loop {
        if let Ok(list) = running(&docker).await {
            let mut wanted: Vec<(Running, Vec<usize>)> = list
                .into_iter()
                .filter(|c| !is_own(&c.id, &own_id))
                .filter(|c| logs_refusal(&c.target(), &allowed, &own_id).is_none())
                .filter_map(|c| {
                    let rules = compiled.log_rules_for(&c.subject());
                    (!rules.is_empty()).then_some((c, rules))
                })
                .collect();
            wanted.truncate(MAX_FOLLOWED);
            followed.0.retain(|id, task| {
                let keep = !task.is_finished() && wanted.iter().any(|(c, _)| &c.id == id);
                if !keep {
                    task.abort();
                }
                keep
            });
            for (container, rules) in wanted {
                if followed.0.contains_key(&container.id) {
                    continue;
                }
                let task = tokio::spawn(follow(
                    docker.clone(),
                    container.id.clone(),
                    container.name,
                    rules,
                    Arc::clone(&compiled),
                    Arc::clone(&cooldowns),
                    found.clone(),
                ));
                followed.0.insert(container.id, task);
            }
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

struct FollowGuard(HashMap<String, JoinHandle<()>>);

impl Drop for FollowGuard {
    fn drop(&mut self) {
        for task in self.0.values() {
            task.abort();
        }
    }
}

/// One container's new lines, grouped into entries and matched.
async fn follow(
    docker: Docker,
    id: String,
    name: String,
    rules: Vec<usize>,
    compiled: Arc<Compiled>,
    cooldowns: Arc<std::sync::Mutex<Cooldowns>>,
    found: mpsc::Sender<Found>,
) {
    let options = LogsOptionsBuilder::new()
        .follow(true)
        .stdout(true)
        .stderr(true)
        .timestamps(true)
        .since(i32::try_from(now_s()).unwrap_or(i32::MAX))
        .build();
    let mut stream = docker.logs(&id, Some(options));
    let mut grouper = Grouper::default();
    let gap = Duration::from_nanos(u64::try_from(GROUP_GAP_NS).unwrap_or(50_000_000) * 2);
    loop {
        let entries = match tokio::time::timeout(gap, stream.next()).await {
            // Quiet for a moment: the entry being collected is complete.
            Err(_) => grouper.flush().into_iter().collect(),
            Ok(None | Some(Err(_))) => return,
            Ok(Some(Ok(item))) => {
                let (stream_kind, bytes) = match item {
                    bollard::container::LogOutput::StdErr { message } => (Stream::Err, message),
                    bollard::container::LogOutput::StdOut { message }
                    | bollard::container::LogOutput::Console { message } => (Stream::Out, message),
                    bollard::container::LogOutput::StdIn { .. } => continue,
                };
                let frame = String::from_utf8_lossy(&bytes);
                let (at_ns, text) = split_time(&frame);
                let mut entries = Vec::new();
                for line in text.lines() {
                    entries.extend(grouper.push(at_ns, stream_kind, clean_line(line)));
                }
                entries
            }
        };
        for entry in entries {
            let matches = {
                let Ok(mut cooldowns) = cooldowns.lock() else {
                    return;
                };
                compiled.log_matches(&rules, &name, &entry, now_s(), &mut cooldowns)
            };
            for m in matches {
                // Full: dropped, not waited for (a flood mustn't stall reading).
                let _ = found.try_send(Found::Log(m));
            }
        }
    }
}

fn is_own(id: &str, own_id: &str) -> bool {
    !own_id.is_empty() && !id.is_empty() && (id.starts_with(own_id) || own_id.starts_with(id))
}

/// The engine's container events, matched.
async fn watch_events(
    docker: Docker,
    compiled: Arc<Compiled>,
    own_id: String,
    found: mpsc::Sender<Found>,
) {
    let mut cooldowns = Cooldowns::default();
    loop {
        let filters = HashMap::from([("type", vec!["container"])]);
        let options = EventsOptionsBuilder::new().filters(&filters).build();
        let mut stream = docker.events(Some(options));
        while let Some(Ok(event)) = stream.next().await {
            let Some(action) = event.action.as_deref() else {
                continue;
            };
            let Some(name) = EventName::from_engine(action) else {
                continue;
            };
            let Some(actor) = event.actor else { continue };
            if is_own(&actor.id.unwrap_or_default(), &own_id) {
                continue;
            }
            let attributes = actor.attributes.unwrap_or_default();
            let container = attributes.get("name").cloned().unwrap_or_default();
            let image = attributes.get("image").cloned().unwrap_or_default();
            let exit_code = attributes
                .get("exitCode")
                .and_then(|code| code.parse().ok());
            // Docker puts the labels among the attributes, next to name and image.
            let labels: Vec<(String, String)> = attributes
                .iter()
                .filter(|(key, _)| !matches!(key.as_str(), "name" | "image" | "exitCode"))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            let stack = attributes.get(STACK_LABEL).map(String::as_str);
            let subject = Subject {
                name: &container,
                image: &image,
                labels: &labels,
                stack,
                machine: "",
            };
            for m in compiled.event_matches(&subject, name, exit_code, now_s(), &mut cooldowns) {
                let _ = found.try_send(Found::Event(m));
            }
        }
        // The engine restarted or the stream broke: listen again shortly.
        tokio::time::sleep(LOOK_EVERY).await;
    }
}
