//! Deploying a stack through systemd (C3): reload so the quadlet generator
//! makes the units, check each one loaded (a `not-found` unit means Podman
//! refused its file), then start or restart the top units and wait for
//! them. The order and putting back belong to the caller (Ghostship); these
//! are the steps, over a [`Systemd`] that is the real bus or a fake in
//! tests.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use bollard::Docker;
use ghostship_proto::ContainerAction;
use ghostship_proto::stacks::files::{file_kind, pod_of, stem, unit_names};
use ghostship_proto::stacks::{MAX_OUTPUT_LINES, PRE_PULL_SECONDS, StackFile};
use zbus::Connection;

use crate::progress::Tracker;
use crate::systemd::Acted;

/// Which of `images` the host doesn't have.
pub async fn lacking(docker: &Docker, images: &[String]) -> Vec<String> {
    let mut lacking = Vec::new();
    for image in images {
        if let Err(bollard::errors::Error::DockerResponseServerError {
            status_code: 404, ..
        }) = docker.inspect_image(image).await
        {
            lacking.push(image.clone());
        }
    }
    lacking
}

/// Downloads `images` ahead of the units that would, saying each part as it
/// comes: the run's page can then show it, and systemd's limit on a start
/// doesn't cut a long one off. What fails here is left to Podman as the unit
/// starts, which then says why.
pub async fn fetch(docker: &Docker, images: &[String], progress: &Tracker) {
    use futures_util::StreamExt;
    let slow = docker
        .clone()
        .with_timeout(Duration::from_secs(PRE_PULL_SECONDS));
    progress.all_listed(false);
    let all = tokio::time::timeout(Duration::from_secs(PRE_PULL_SECONDS), async {
        let mut whole = true;
        for image in images {
            let options = bollard::query_parameters::CreateImageOptionsBuilder::new()
                .from_image(image)
                .build();
            let mut pulling = slow.create_image(Some(options), None, None);
            while let Some(line) = pulling.next().await {
                match line {
                    Ok(line) => progress.pulled(&line),
                    Err(_) => {
                        whole = false;
                        break;
                    }
                }
            }
        }
        whole
    })
    .await;
    if matches!(all, Ok(true)) {
        progress.pull_done();
    }
}

/// What deploying needs of systemd.
#[allow(async_fn_in_trait)]
pub trait Systemd {
    async fn reload(&self) -> Result<(), String>;
    /// `LoadState` and the file the unit comes from.
    async fn load_state(&self, unit: &str) -> Result<(String, String), String>;
    async fn act(&self, unit: &str, action: ContainerAction) -> Result<(), Acted>;
    /// Clears a stopped unit's `failed` state, so a removed file's unit
    /// doesn't stay listed as `not-found failed`. Best effort.
    async fn reset_failed(&self, _unit: &str) {}
    /// Whether the unit runs now, or is on its way to. `Err`: systemd
    /// couldn't be asked.
    async fn runs(&self, _unit: &str) -> Result<bool, String> {
        Ok(false)
    }
    /// The container and pod names the unit would take over as it starts
    /// ([`crate::systemd::replaced_names`]): `(pod, name)`.
    async fn replaced_names(&self, _unit: &str) -> Result<Vec<(bool, String)>, String> {
        Ok(Vec::new())
    }
}

impl Systemd for Connection {
    async fn reload(&self) -> Result<(), String> {
        crate::systemd::reload(self).await
    }
    async fn load_state(&self, unit: &str) -> Result<(String, String), String> {
        crate::systemd::load_state(self, unit).await
    }
    async fn act(&self, unit: &str, action: ContainerAction) -> Result<(), Acted> {
        crate::systemd::act(self, unit, action).await
    }
    async fn reset_failed(&self, unit: &str) {
        crate::systemd::reset_failed(self, unit).await;
    }
    async fn runs(&self, unit: &str) -> Result<bool, String> {
        crate::systemd::runs(self, unit).await
    }
    async fn replaced_names(&self, unit: &str) -> Result<Vec<(bool, String)>, String> {
        crate::systemd::replaced_names(self, unit).await
    }
}

/// At most 6 reloads a minute per Ghostship: a reload runs every generator
/// on the machine.
#[derive(Debug, Default)]
pub struct ReloadLimit {
    times: VecDeque<Instant>,
}

pub const RELOADS_A_MINUTE: usize = 6;
pub const TOO_MANY_RELOADS: &str = "too many reloads: try again in a minute";

impl ReloadLimit {
    pub fn take(&mut self, now: Instant) -> bool {
        while self
            .times
            .front()
            .is_some_and(|then| now.duration_since(*then) >= Duration::from_secs(60))
        {
            self.times.pop_front();
        }
        if self.times.len() >= RELOADS_A_MINUTE {
            return false;
        }
        self.times.push_back(now);
        true
    }
}

/// Every unit the files make, with the file that makes it.
pub fn units_of(files: &[StackFile]) -> Vec<(String, String)> {
    files
        .iter()
        .flat_map(|file| {
            let kind = file_kind(&file.name).unwrap_or("");
            unit_names(kind, stem(&file.name), &file.text)
                .into_iter()
                .map(|unit| (file.name.clone(), unit))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The units started for a stack, in file order: each `.pod`, each
/// `.kube`, and each `.container` without `Pod=`. Networks, volumes and a
/// pod's containers start as their dependencies.
pub fn top_units(files: &[StackFile]) -> Vec<String> {
    files
        .iter()
        .filter(|file| match file_kind(&file.name) {
            Some("pod" | "kube") => true,
            Some("container") => pod_of(&file.text).is_none(),
            _ => false,
        })
        .flat_map(|file| {
            let kind = file_kind(&file.name).unwrap_or("");
            unit_names(kind, stem(&file.name), &file.text)
        })
        .collect()
}

/// The units made by the files a write removes, so they are stopped before
/// the files go (a unit whose file is gone would keep running as
/// `not-found` after the reload). Volumes and networks first, containers
/// after: [`act_on_units`] stops in reverse, so the containers stop first.
pub fn units_of_removed(current: &[StackFile], remove: &[String]) -> Vec<String> {
    let removed: Vec<StackFile> = current
        .iter()
        .filter(|file| remove.contains(&file.name))
        .cloned()
        .collect();
    let mut units = support_units(&removed);
    units.extend(top_units(&removed));
    units
}

/// The units of a stack's `.volume`, `.network`, `.image` and `.build`
/// files: one-shot services that stay active once done, so they are
/// stopped after the containers when their files go (found in the Task 12
/// rerun: left `not-found active exited` after Remove).
pub fn support_units(files: &[StackFile]) -> Vec<String> {
    files
        .iter()
        .filter(|file| {
            matches!(
                file_kind(&file.name),
                Some("volume" | "network" | "image" | "build")
            )
        })
        .flat_map(|file| {
            let kind = file_kind(&file.name).unwrap_or("");
            unit_names(kind, stem(&file.name), &file.text)
        })
        .collect()
}

/// Reload, within the limit.
pub async fn reload(sd: &impl Systemd, limit: &mut ReloadLimit) -> Result<(), String> {
    if !limit.take(Instant::now()) {
        return Err(TOO_MANY_RELOADS.to_string());
    }
    sd.reload().await
}

/// After a reload: the files whose units didn't load (Podman's generator
/// refused them), in order.
pub async fn refused_files(sd: &impl Systemd, files: &[StackFile]) -> Vec<String> {
    let mut refused: Vec<String> = Vec::new();
    for (file, unit) in units_of(files) {
        let loaded = sd
            .load_state(&unit)
            .await
            .is_ok_and(|(load, _)| load != "not-found");
        if !loaded && !refused.contains(&file) {
            refused.push(file);
        }
    }
    refused
}

/// Before a stack's first write of a name: a unit it would make that is
/// already loaded from somewhere else (a unit file of its own, or another
/// quadlet). `ours` says whether a source path is this stack's file. Fails
/// closed: a unit systemd can't answer for, or loaded with no file, counts.
pub async fn systemd_clash(
    sd: &impl Systemd,
    files: &[StackFile],
    ours: &(dyn Fn(&str) -> bool + Sync),
) -> Option<(String, String)> {
    for (file, unit) in units_of(files) {
        let Ok((load, source)) = sd.load_state(&unit).await else {
            return Some((file, unit));
        };
        if load != "not-found" && !ours(&source) {
            return Some((file, unit));
        }
    }
    None
}

/// Before acting on units: the first that is loaded from somewhere other
/// than this stack's own files (`ours` says whether a source path is), so a
/// `ServiceName=` can't point an action at another service. Fails closed: a
/// unit systemd can't answer for counts as foreign.
pub async fn foreign_unit(
    sd: &impl Systemd,
    units: &[String],
    ours: &(dyn Fn(&str) -> bool + Sync),
) -> Option<String> {
    for unit in units {
        let Ok((load, source)) = sd.load_state(unit).await else {
            return Some(unit.clone());
        };
        if load != "not-found" && !ours(&source) {
            return Some(unit.clone());
        }
    }
    None
}

/// Start, stop or restart the top units (stop in reverse order). The first
/// that fails ends it: its name and why. The lines said, at most
/// [`MAX_OUTPUT_LINES`].
pub async fn act_on_units(
    sd: &impl Systemd,
    units: &[String],
    action: ContainerAction,
) -> Result<Vec<String>, (String, String)> {
    let mut order: Vec<&String> = units.iter().collect();
    if action == ContainerAction::Stop {
        order.reverse();
    }
    let verb = match action {
        ContainerAction::Start => "Started",
        ContainerAction::Stop => "Stopped",
        ContainerAction::Restart | ContainerAction::Update => "Restarted",
        ContainerAction::Kill => "Killed",
        ContainerAction::Pause => "Paused",
        ContainerAction::Resume => "Resumed",
        ContainerAction::HealthCheck => "Checked",
    };
    let mut said: Vec<String> = Vec::new();
    for unit in order {
        sd.act(unit, action)
            .await
            .map_err(|why| (unit.clone(), why.to_string()))?;
        if said.len() < MAX_OUTPUT_LINES {
            said.push(format!("{verb} {unit}"));
        }
    }
    Ok(said)
}

/// The pinned words for a file Podman refused, with the command that shows
/// why on the machine.
pub fn refused_words(file: &str, rootless: bool) -> String {
    let user = if rootless { " -user" } else { "" };
    format!(
        "Podman didn't accept {file}, so the last version was put back. See why on the machine with: /usr/libexec/podman/quadlet -dryrun{user}"
    )
}

#[cfg(test)]
#[path = "stacks_deploy_tests.rs"]
mod tests;
