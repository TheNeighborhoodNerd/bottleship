//! Usage rules: the processor and memory of the containers a usage rule watches, sampled
//! every [`SAMPLE_SECONDS`] and matched (Dozzle samples every second; five is enough for its
//! windows of 15 seconds and up).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use bollard::Docker;
use futures_util::StreamExt;
use ghostship_proto::alerts::watch::{Compiled, MAX_FOLLOWED, MetricState};
use ghostship_proto::alerts::{Cooldowns, SAMPLE_SECONDS};
use tokio::sync::mpsc;

use super::{Found, Running, is_own, now_s, running};

/// Usage of the containers a usage rule watches, every [`SAMPLE_SECONDS`], matched.
pub(super) async fn sample_usage(
    docker: Docker,
    compiled: Arc<Compiled>,
    own_id: String,
    found: mpsc::Sender<Found>,
) {
    let mut watched: HashMap<String, (MetricState, Option<crate::usage::Sample>)> = HashMap::new();
    let mut cooldowns = Cooldowns::default();
    let mut tick = tokio::time::interval(Duration::from_secs(u64::from(SAMPLE_SECONDS)));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let Ok(list) = running(&docker).await else {
            continue;
        };
        let list: Vec<Running> = list
            .into_iter()
            .filter(|c| !is_own(&c.id, &own_id))
            .collect();
        watched.retain(|id, _| list.iter().any(|c| &c.id == id));
        let mut asked = Vec::new();
        for container in &list {
            if !watched.contains_key(&container.id) {
                let state = compiled.metric_state_for(&container.subject());
                if state.is_empty() {
                    continue;
                }
                watched.insert(container.id.clone(), (state, None));
            }
            if watched.contains_key(&container.id) && asked.len() < MAX_FOLLOWED {
                asked.push((container.id.clone(), container.name.clone()));
            }
        }
        // A few at a time: each answer can take a second.
        let answers: Vec<(String, String, Option<crate::usage::Sample>)> =
            futures_util::stream::iter(asked)
                .map(|(id, name)| {
                    let docker = docker.clone();
                    async move {
                        let taken = crate::usage::one_stats(&docker, &id).await.ok();
                        (id, name, taken.as_ref().and_then(crate::usage::sample))
                    }
                })
                .buffer_unordered(8)
                .collect()
                .await;
        let now = now_s();
        for (id, name, taken) in answers {
            let (Some((state, before)), Some(taken)) = (watched.get_mut(&id), taken) else {
                continue;
            };
            // The share since our last sample works for Docker and Podman alike.
            if let Some(before) = before.as_ref() {
                let cpu = f64::from(crate::usage::round_share(
                    before,
                    &taken,
                    u64::from(SAMPLE_SECONDS),
                ));
                #[allow(clippy::cast_precision_loss)]
                let memory = if taken.memory_limit > 0 {
                    taken.memory_used as f64 / taken.memory_limit as f64 * 100.0
                } else {
                    0.0
                };
                for m in compiled.metric_matches(state, &name, cpu, memory, now, &mut cooldowns) {
                    let _ = found.try_send(Found::Metric(m));
                }
            }
            *before = Some(taken);
        }
    }
}
