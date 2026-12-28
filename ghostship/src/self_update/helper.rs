//! `ghostship self-update <socket>`: what the helper container does. It reads
//! only the journal in the data folder, does one step after another, noting
//! each before the next, and removes itself at every ending.

use std::path::Path;
use std::time::Duration;
use tokio::time::Instant;

use bollard::Docker;
use bollard::models::ContainerInspectResponse;
use bollard::query_parameters::{
    CreateImageOptionsBuilder, RemoveContainerOptionsBuilder, RemoveImageOptions,
    RenameContainerOptionsBuilder, StopContainerOptionsBuilder, TagImageOptionsBuilder,
};
use futures_util::StreamExt;
use ghostship_engine::progress::Tracker;
use ghostship_engine::{containers, systemd, update};
use ghostship_proto::ContainerAction;
use ghostship_proto::progress::{Step, UpdateProgress};
use ghostship_proto::self_update::{Ended, PROGRESS_NAME};

use super::{Found, Journal, Runs, Stage, WAIT_SECONDS};
use crate::config::Settings;
use crate::link::now;

/// How often the tag is moved to an arrived image, 10 seconds apart.
const TAG_TRIES: u32 = 4;
/// How long the download may take.
const PULL: Duration = Duration::from_secs(15 * 60);
/// The name that keeps the old image from being cleaned up.
const PREVIOUS: (&str, &str) = ("ghostship", "previous");
/// A new one that isn't running for this long didn't start.
const DOWN_SECONDS: i64 = 60;
/// The least a watch lasts, also after the helper itself started again.
const LEAST_SECONDS: i64 = 120;
/// How long a put-back tries to do all of it, before it starts the old one
/// with what could be done.
const PUT_BACK_SECONDS: i64 = 300;

/// What a step leads to.
enum Next {
    On(Stage),
    End(Ended),
}

/// The helper's whole life.
pub async fn run(settings: &Settings, socket: &str) -> Result<(), String> {
    let docker = containers::connect(socket)?;
    let data = settings.data.as_path();
    match super::journal(data) {
        Some(mut journal) => go(settings, &docker, &mut journal).await,
        // Its restart policy starts it again.
        None if !super::no_run(data) => {
            return Err("the update's journal can't be read just now".to_string());
        }
        None => super::tidy(data),
    }
    // Gone: with `always` as its restart policy it would start again.
    let own = containers::own_id();
    let force = RemoveContainerOptionsBuilder::new()
        .v(false)
        .force(true)
        .build();
    if let Err(error) = docker.remove_container(&own, Some(force)).await {
        tokio::time::sleep(Duration::from_secs(60)).await;
        return Err(format!("the helper couldn't remove itself: {error}"));
    }
    Ok(())
}

async fn go(settings: &Settings, docker: &Docker, journal: &mut Journal) {
    let data = settings.data.as_path();
    journal.tries += 1;
    let _ = super::write(data, journal);
    // Cut off around the new one's start, the heartbeat left may be the old
    // one's: only one written from here on counts.
    if matches!(journal.stage, Stage::Start | Stage::Watch)
        && let Err(why) = super::forget_beat(data)
    {
        eprintln!("{why}");
    }
    // Cut off between the download and the tag going back, a restart of the
    // host starts the new image before it was looked at.
    let strayed =
        journal.tries > 1 && journal.stage == Stage::Fetch && another_runs(docker, journal).await;
    // One that arrived is finished, however often the helper was cut off.
    if journal.tries > super::MAX_TRIES && !journal.arrived {
        // Before the swap nothing was touched. After it the old one goes
        // back, and that is tried as often again.
        let over = if journal.stage == Stage::Fetch && !strayed {
            Some(Ended::Failed)
        } else {
            (journal.tries > 2 * super::MAX_TRIES).then_some(Ended::ByHand)
        };
        if let Some(end) = over {
            eprintln!("The update was given up after {} tries.", journal.tries - 1);
            // At whatever stage: a restart must not start a version nobody
            // proved.
            let tagged = tag_back(docker, journal).await;
            super::close(data, journal, end, now());
            // A quadlet's unit starts what the tag names: not unless that is
            // the old image.
            if end == Ended::ByHand && (tagged || journal.runs == Runs::Container) {
                one_start(docker, journal).await;
            }
            return;
        }
        if journal.stage != Stage::PutBack {
            journal.failed = Some(Ended::Failed);
            journal.stage = Stage::PutBack;
        }
    }
    let (tracker, seen) = Tracker::new(PROGRESS_NAME, false);
    tracker.plan(&[
        Step::Checking,
        Step::Downloading,
        Step::Restarting,
        Step::Returning,
    ]);
    let writer = tokio::spawn(write_progress(data.to_path_buf(), seen));
    let begun = now();
    // A restart of the host starts a quadlet's unit from the tag, which names
    // the old image while the new one is watched. The new one hasn't failed.
    if journal.tries > 1
        && !journal.arrived
        && journal.stage == Stage::Watch
        && matches!(journal.runs, Runs::Quadlet { .. })
        && let Some(new) = &journal.new_image
        && running_on(docker, &journal.name, new).await.is_none()
    {
        journal.stage = Stage::Start;
    }
    loop {
        let next = match journal.stage {
            Stage::Fetch => fetch(settings, docker, journal, &tracker).await,
            Stage::Swap => swap(data, docker, journal, &tracker).await,
            Stage::Start => start(data, docker, journal).await,
            Stage::Watch => watch(data, docker, journal, begun).await,
            Stage::PutBack => put_back(data, docker, journal).await,
        };
        let next = match next {
            // Refused, but it runs: the old one has to be put back.
            Next::End(result) if strayed && journal.stage == Stage::Fetch => {
                journal.failed = Some(result);
                Next::On(Stage::PutBack)
            }
            next => next,
        };
        match next {
            Next::On(stage) => {
                journal.stage = stage;
                // Before the swap an unwritten step stops the run; after it,
                // going on is what leaves a Ghostship running.
                if let Err(why) = super::write(data, journal) {
                    eprintln!("{why}");
                    if stage == Stage::Swap {
                        super::close(data, journal, Ended::Failed, now());
                        break;
                    }
                }
            }
            Next::End(result) => {
                eprintln!("The update of Ghostship ended: {result:?}.");
                super::close(data, journal, result, now());
                if journal.left {
                    remove_old(docker, journal).await;
                }
                // A full disk can have refused the note; closing made room.
                if matches!(result, Ended::DidntStart | Ended::DidntReach)
                    && let Some(new) = &journal.new_image
                {
                    super::refuse(data, new);
                }
                break;
            }
        }
    }
    writer.abort();
}

/// What the old Ghostship passes on to Bottleship while it still runs.
async fn write_progress(
    data: std::path::PathBuf,
    mut seen: tokio::sync::watch::Receiver<UpdateProgress>,
) {
    loop {
        let progress = seen.borrow_and_update().clone();
        if let Ok(bytes) = serde_json::to_vec(&progress) {
            let _ = super::put(&super::folder(&data).join("progress.json"), &bytes);
        }
        if seen.changed().await.is_err() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

async fn tag(docker: &Docker, image: &str, repo: &str, tag: &str) -> Result<(), String> {
    docker
        .tag_image(
            image,
            Some(TagImageOptionsBuilder::new().repo(repo).tag(tag).build()),
        )
        .await
        .map_err(|error| format!("{repo}:{tag} couldn't be tagged: {error}"))
}

/// Points the tag the host uses at `image`.
async fn point(docker: &Docker, journal: &Journal, image: &str) -> Result<(), String> {
    let (repo, name) = update::split_reference(&journal.reference);
    tag(docker, image, repo, name).await
}

/// Given up with perhaps nothing running: one try at starting the old one.
/// Only once the run is closed, so that a helper that dies doing it isn't
/// started for ever.
async fn one_start(docker: &Docker, journal: &Journal) {
    let started = match &journal.runs {
        Runs::Quadlet { unit: name } => unit(journal, name, ContainerAction::Start).await,
        Runs::Container => {
            // Never two at once: the new one goes first.
            if let Err(why) = new_gone(docker, journal, true).await {
                Err(why)
            } else {
                if let Err(why) = named_back(docker, journal).await {
                    eprintln!("{why}");
                }
                // Before the start: once it runs it may remove this helper.
                if let Err(why) = restart_policy(docker, &journal.old_id, policy(journal)).await {
                    eprintln!("{why}");
                }
                let started = docker
                    .start_container(&journal.old_id, None)
                    .await
                    .map_err(|error| error.to_string());
                if old_runs(docker, journal).await {
                    Ok(())
                } else {
                    started
                }
            }
        }
    };
    if let Err(why) = started {
        eprintln!("The old Ghostship couldn't be started: {why}");
    }
}

/// Before a run is given up with the download perhaps just done: the tag
/// names the old image again, or a restart would start one nobody looked at.
pub(super) async fn tag_back(docker: &Docker, journal: &Journal) -> bool {
    point(docker, journal, &journal.old_image)
        .await
        .inspect_err(|why| eprintln!("{why}"))
        .is_ok()
}

async fn image_id(docker: &Docker, name: &str) -> Option<String> {
    docker.inspect_image(name).await.ok()?.id
}

async fn version_of(docker: &Docker, image: &str) -> Option<String> {
    let found = docker.inspect_image(image).await.ok()?;
    let labels = found.config?.labels?;
    labels.get("org.opencontainers.image.version").cloned()
}

/// Removes an image nothing uses; one in use is left (the engine refuses).
async fn remove_image(docker: &Docker, id: &str) {
    let _ = docker
        .remove_image(id, None::<RemoveImageOptions>, None)
        .await;
}

async fn fetch(
    settings: &Settings,
    docker: &Docker,
    journal: &mut Journal,
    tracker: &Tracker,
) -> Next {
    let login = crate::registries::docker_login_for(settings, &journal.reference);
    let options = CreateImageOptionsBuilder::new()
        .from_image(&journal.reference)
        .build();
    tracker.all_listed(!update::is_podman(docker).await);
    tracker.step(Step::Downloading);
    let slow = docker.clone().with_timeout(PULL);
    let mut pulling = slow.create_image(Some(options), None, login);
    let pulled = tokio::time::timeout(PULL, async {
        while let Some(line) = pulling.next().await {
            tracker.pulled(&line.map_err(|error| error.to_string())?);
        }
        Ok::<(), String>(())
    })
    .await
    .unwrap_or_else(|_| Err("it took too long".to_string()));
    // A failed download stops everything: whatever this machine already has
    // under the tag is never used instead.
    if let Err(why) = pulled {
        eprintln!("The new image couldn't be downloaded: {why}");
        return Next::End(Ended::DownloadFailed);
    }
    tracker.pull_done();
    let Some(new) = image_id(docker, &journal.reference).await else {
        return Next::End(Ended::Failed);
    };
    // The download moved the tag. It goes back at once, and moves to the new
    // image only when that one has arrived.
    if let Err(why) = point(docker, journal, &journal.old_image).await {
        eprintln!("{why}");
        return Next::End(Ended::Failed);
    }
    journal.to = version_of(docker, &new).await;
    let running = version_of(docker, &journal.old_image)
        .await
        .unwrap_or_default();
    let no = super::decide(&Found {
        same_image: new == journal.old_image,
        refused: super::refused(&settings.data).is_some_and(|refused| refused == new),
        running: &running,
        own: env!("CARGO_PKG_VERSION"),
        new: journal.to.as_deref(),
        bottleship: &journal.bottleship,
    });
    if let Some(end) = no {
        if new != journal.old_image {
            remove_image(docker, &new).await;
        }
        return Next::End(end);
    }
    journal.new_image = Some(new);
    journal.before_previous = image_id(docker, "ghostship:previous").await;
    if let Err(why) = tag(docker, &journal.old_image, PREVIOUS.0, PREVIOUS.1).await {
        eprintln!("{why}");
        return Next::End(Ended::Failed);
    }
    Next::On(Stage::Swap)
}

fn old_name(journal: &Journal) -> String {
    format!("{}{}", journal.name, update::OLD_SUFFIX)
}

/// The container of exactly this name. `Ok(None)` only where the engine says
/// there is none: an engine that can't answer says nothing about it.
async fn named(docker: &Docker, name: &str) -> Result<Option<ContainerInspectResponse>, String> {
    use bollard::errors::Error::DockerResponseServerError as Answered;
    match docker.inspect_container(name, None).await {
        Ok(found) => {
            let is = found.name.as_deref().unwrap_or_default();
            Ok((is.trim_start_matches('/') == name).then_some(found))
        }
        Err(Answered {
            status_code: 404, ..
        }) => Ok(None),
        Err(error) => Err(format!("{name} couldn't be looked at: {error}")),
    }
}

fn runs(found: &ContainerInspectResponse) -> bool {
    found.state.as_ref().and_then(|state| state.running) == Some(true)
}

/// Whether the container of this name runs `image`: its id.
async fn running_on(docker: &Docker, name: &str, image: &str) -> Option<String> {
    let found = named(docker, name).await.ok()??;
    (runs(&found) && found.image.as_deref() == Some(image))
        .then_some(found.id)
        .flatten()
}

async fn restart_policy(
    docker: &Docker,
    id: &str,
    policy: bollard::models::RestartPolicy,
) -> Result<(), String> {
    docker
        .update_container(
            id,
            bollard::models::ContainerUpdateBody {
                restart_policy: Some(policy),
                ..Default::default()
            },
        )
        .await
        .map_err(|error| format!("the restart policy couldn't be set: {error}"))
}

fn never() -> bollard::models::RestartPolicy {
    bollard::models::RestartPolicy {
        name: Some(bollard::models::RestartPolicyNameEnum::NO),
        maximum_retry_count: None,
    }
}

fn policy(journal: &Journal) -> bollard::models::RestartPolicy {
    use bollard::models::RestartPolicyNameEnum as Name;
    let name = match journal.restart_policy.as_deref() {
        Some("always") => Name::ALWAYS,
        Some("unless-stopped") => Name::UNLESS_STOPPED,
        Some("on-failure") => Name::ON_FAILURE,
        _ => Name::NO,
    };
    bollard::models::RestartPolicy {
        maximum_retry_count: journal.restart_retries.filter(|_| name == Name::ON_FAILURE),
        name: Some(name),
    }
}

async fn unit(journal: &Journal, unit: &str, action: ContainerAction) -> Result<(), String> {
    let address = journal.systemd.as_deref().unwrap_or_default();
    let bus = systemd::connect(address).await?;
    systemd::act(&bus, unit, action)
        .await
        .map_err(|error| error.to_string())
}

/// Stops the old one and, once it is stopped, copies its state.
async fn swap(data: &Path, docker: &Docker, journal: &mut Journal, tracker: &Tracker) -> Next {
    tracker.step(Step::Restarting);
    // For the old one to say so before it stops.
    tokio::time::sleep(Duration::from_secs(3)).await;
    // Said: the one that comes back must not say it again.
    let _ = std::fs::remove_file(super::folder(data).join("progress.json"));
    // The name the old one is set aside under, free before anything stops.
    if journal.runs == Runs::Container {
        let room = match super::note_aside(data, &journal.old_id) {
            Ok(()) => make_room(data, docker, journal).await,
            Err(why) => Err(why),
        };
        if let Err(why) = room {
            eprintln!("{why}");
            if old_runs(docker, journal).await {
                // A try cut off earlier may have set "no" already.
                let _ = restart_policy(docker, &journal.old_id, policy(journal)).await;
                return Next::End(Ended::Failed);
            }
            journal.failed = Some(Ended::Failed);
            return Next::On(Stage::PutBack);
        }
    }
    // Not to be restarted by the engine while the new one is tried. Where
    // that can't be set, and nothing is touched yet, it ends here.
    if journal.runs == Runs::Container
        && let Err(why) = restart_policy(docker, &journal.old_id, never()).await
    {
        eprintln!("{why}");
        if old_runs(docker, journal).await {
            // "No" may be in place all the same, from a try cut off or an
            // answer that got lost: then it wouldn't come back after a reboot.
            let _ = restart_policy(docker, &journal.old_id, policy(journal)).await;
            return Next::End(Ended::Failed);
        }
        journal.failed = Some(Ended::Failed);
        return Next::On(Stage::PutBack);
    }
    let stopped = match &journal.runs {
        Runs::Quadlet { unit: name } => unit(journal, name, ContainerAction::Stop).await,
        Runs::Container => aside(docker, journal).await,
    };
    if let Err(why) = stopped {
        eprintln!("The old Ghostship couldn't be stopped: {why}");
        journal.failed = Some(Ended::Failed);
        return Next::On(Stage::PutBack);
    }
    if let Err(why) = super::copy_state(data) {
        eprintln!("{why}");
        journal.failed = Some(Ended::Failed);
        return Next::On(Stage::PutBack);
    }
    journal.swapped = now();
    Next::On(Stage::Start)
}

/// Whether a container under the name the old one is set aside as is one an
/// earlier update left there: stopped, and set aside by us.
pub(super) fn is_leftover(data: &Path, found: &ContainerInspectResponse) -> bool {
    !runs(found)
        && found
            .id
            .as_ref()
            .is_some_and(|id| super::set_aside(data).contains(id))
}

/// Removes what an earlier update left under the name the old one is renamed
/// to. Anything else there ends the run, with nothing stopped.
async fn make_room(data: &Path, docker: &Docker, journal: &Journal) -> Result<(), String> {
    use bollard::errors::Error::DockerResponseServerError as Answered;
    let name = old_name(journal);
    let found = match docker.inspect_container(&name, None).await {
        Ok(found) => found,
        Err(Answered {
            status_code: 404, ..
        }) => return Ok(()),
        Err(error) => return Err(format!("{name} couldn't be looked at: {error}")),
    };
    // Renamed already, by a try that was cut off.
    if found.id.as_deref() == Some(journal.old_id.as_str()) {
        return Ok(());
    }
    if !is_leftover(data, &found) {
        return Err(format!("another container is called {name}"));
    }
    let gently = RemoveContainerOptionsBuilder::new()
        .v(false)
        .force(false)
        .build();
    docker
        .remove_container(&found.id.unwrap_or_default(), Some(gently))
        .await
        .map_err(|error| format!("{name} couldn't be removed: {error}"))
}

/// The old container, once the new one has taken over. Never by force.
async fn remove_old(docker: &Docker, journal: &Journal) -> bool {
    let gently = RemoveContainerOptionsBuilder::new()
        .v(false)
        .force(false)
        .build();
    docker
        .remove_container(&journal.old_id, Some(gently))
        .await
        .inspect_err(|error| eprintln!("The old container couldn't be removed: {error}"))
        .is_ok()
}

/// Docker and `podman run`: the old container stopped and renamed out of the
/// way.
async fn aside(docker: &Docker, journal: &Journal) -> Result<(), String> {
    let old = docker
        .inspect_container(&journal.old_id, None)
        .await
        .map_err(|error| error.to_string())?;
    if runs(&old) {
        docker
            .stop_container(
                &journal.old_id,
                Some(StopContainerOptionsBuilder::new().t(30).build()),
            )
            .await
            .map_err(|error| error.to_string())?;
    }
    if old.name.unwrap_or_default().trim_start_matches('/') == journal.name {
        docker
            .rename_container(
                &journal.old_id,
                RenameContainerOptionsBuilder::new()
                    .name(&old_name(journal))
                    .build(),
            )
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

async fn start(data: &Path, docker: &Docker, journal: &mut Journal) -> Next {
    let Some(new) = journal.new_image.clone() else {
        journal.failed = Some(Ended::Failed);
        return Next::On(Stage::PutBack);
    };
    // The new one is made with the tag naming it, so it keeps the tag's name.
    let started = match point(docker, journal, &new).await {
        Ok(()) => {
            let waiting = running_on(docker, &journal.name, &new).await.is_none();
            // Started by a restart of the host, the unit runs the old image,
            // and starting it again would change nothing.
            if waiting
                && let Runs::Quadlet { unit: name } = &journal.runs
                && let Err(why) = unit(journal, name, ContainerAction::Stop).await
            {
                eprintln!("{why}");
            }
            // Nothing of ours runs now: a heartbeat left here is the old one's,
            // and mustn't count as the new one having reached Bottleship.
            let forgotten = if waiting {
                super::forget_beat(data)
            } else {
                Ok(())
            };
            match (forgotten, &journal.runs) {
                (Err(why), _) => Err(why),
                (Ok(()), Runs::Quadlet { unit: name }) => {
                    unit(journal, name, ContainerAction::Start).await
                }
                (Ok(()), Runs::Container) => make_new(docker, journal, &new).await,
            }
        }
        Err(why) => Err(why),
    };
    // Back at once: after a crash or a power cut the old one starts.
    let back = point(docker, journal, &journal.old_image).await;
    if let Err(why) = started.and(back) {
        eprintln!("The new Ghostship didn't start: {why}");
        journal.failed = Some(Ended::DidntStart);
        return Next::On(Stage::PutBack);
    }
    journal.new_id = named(docker, &journal.name)
        .await
        .ok()
        .flatten()
        .and_then(|found| found.id);
    Next::On(Stage::Watch)
}

async fn make_new(docker: &Docker, journal: &Journal, new: &str) -> Result<(), String> {
    // One that can't be looked at may be half made: cleared below.
    let id = match named(docker, &journal.name).await.ok().flatten() {
        // Made before the helper was cut off.
        Some(found) if found.image.as_deref() == Some(new) => found.id.unwrap_or_default(),
        Some(_) => return Err(format!("another container is called {}", journal.name)),
        None => {
            super::host::clear_wreck(docker, &journal.name).await;
            let old = docker
                .inspect_container(&journal.old_id, None)
                .await
                .map_err(|error| error.to_string())?;
            // Its own user-namespace words are set from the journal below, so
            // no socket is asked here.
            let (mut body, networks) = update::made_again(
                docker,
                "",
                &old,
                &journal.old_image,
                &journal.old_id,
                &journal.reference,
            )
            .await;
            // It was turned off on the old one before this was read.
            if let Some(host) = body.host_config.as_mut() {
                host.restart_policy = Some(policy(journal));
                if journal.userns.is_some() {
                    host.userns_mode.clone_from(&journal.userns);
                }
            }
            let mut claim = update::Claim::none();
            update::make(docker, &journal.name, new, body, networks, &mut claim).await?
        }
    };
    docker
        .start_container(&id, None)
        .await
        .map_err(|error| error.to_string())
}

async fn watch(data: &Path, docker: &Docker, journal: &mut Journal, begun: i64) -> Next {
    let Some(new) = journal.new_image.clone() else {
        journal.failed = Some(Ended::Failed);
        return Next::On(Stage::PutBack);
    };
    // It had arrived, and the helper was cut off while tidying up.
    if journal.arrived {
        return arrived(docker, journal, &new).await;
    }
    // Counted on a clock that can't be set, from what is left of the wait.
    let left = (journal.swapped + WAIT_SECONDS).max(begun + LEAST_SECONDS) - now();
    let until = Instant::now() + seconds(left.clamp(LEAST_SECONDS, WAIT_SECONDS));
    let mut ran = false;
    let mut seen_at = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        if running_on(docker, &journal.name, &new).await.is_some() {
            ran = true;
            seen_at = Instant::now();
            if crate::health::beat(data).is_some_and(|beat| super::arrived(&beat)) {
                journal.arrived = true;
                if let Err(why) = super::write(data, journal) {
                    // Without the note nothing is removed: the old one stays.
                    eprintln!("{why}");
                    if let Err(why) = point(docker, journal, &new).await {
                        eprintln!("{why}");
                    }
                    return Next::End(Ended::Updated);
                }
                return arrived(docker, journal, &new).await;
            }
        }
        let down = seen_at.elapsed() > seconds(DOWN_SECONDS);
        if down || Instant::now() > until {
            journal.failed = Some(if ran && !down {
                Ended::DidntReach
            } else {
                Ended::DidntStart
            });
            return Next::On(Stage::PutBack);
        }
    }
}

fn seconds(n: i64) -> Duration {
    Duration::from_secs(n.unsigned_abs())
}

/// Points the tag at the new image, trying again a few times: where it stays
/// on the old one, the next restart of a quadlet runs the old version.
pub(super) async fn point_at_new(docker: &Docker, journal: &Journal, new: &str) -> bool {
    for left in (0..TAG_TRIES).rev() {
        match point(docker, journal, new).await {
            Ok(()) => return true,
            Err(why) => eprintln!("{why}"),
        }
        if left > 0 {
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    }
    false
}

/// Whether the container of this name is seen running `image` within about
/// half a minute. Looks the engine can't answer aren't counted, for a minute.
async fn seen_running(docker: &Docker, name: &str, image: &str) -> bool {
    let (mut looks, mut silent) = (0, 0);
    while looks < 10 && silent < 20 {
        match named(docker, name).await {
            Ok(Some(found)) if runs(&found) && found.image.as_deref() == Some(image) => {
                return true;
            }
            Ok(_) => looks += 1,
            Err(why) => {
                eprintln!("{why}");
                silent += 1;
            }
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    false
}

/// Whether the new one runs under the name, started here where it doesn't
/// (after a restart of the host nothing else may start it).
async fn new_runs(docker: &Docker, journal: &Journal, new: &str, id: &str) -> bool {
    for _ in 0..10 {
        if running_on(docker, &journal.name, new).await.is_some() {
            return true;
        }
        if let Err(error) = docker.start_container(id, None).await {
            eprintln!("The new Ghostship couldn't be started: {error}");
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    running_on(docker, &journal.name, new).await.is_some()
}

/// The tag moves to the new image, the old container goes once the new one is
/// seen running, and so does the image before the old one: one earlier image
/// stays on a host, never more.
async fn arrived(docker: &Docker, journal: &mut Journal, new: &str) -> Next {
    let tagged = point_at_new(docker, journal, new).await;
    match &journal.runs {
        // Started by a restart of the host before the tag moved, the unit
        // still runs the old image.
        Runs::Quadlet { unit: name } => {
            if !seen_running(docker, &journal.name, new).await {
                // Only with the tag on the new one: else it starts the old.
                if tagged {
                    for action in [ContainerAction::Stop, ContainerAction::Start] {
                        if let Err(why) = unit(journal, name, action).await {
                            eprintln!("{why}");
                        }
                    }
                }
                if !(tagged && seen_running(docker, &journal.name, new).await) {
                    eprintln!("The new Ghostship isn't running: the old one goes back.");
                    journal.arrived = false;
                    journal.failed = Some(Ended::Failed);
                    return Next::On(Stage::PutBack);
                }
            }
        }
        Runs::Container => {
            // An engine that is restarting passes.
            let mut found = named(docker, &journal.name).await;
            for _ in 0..6 {
                if found.is_ok() {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(10)).await;
                found = named(docker, &journal.name).await;
            }
            let ours = match &found {
                Ok(Some(one)) if one.image.as_deref() == Some(new) => {
                    let id = one.id.clone().unwrap_or_default();
                    new_runs(docker, journal, new, &id).await
                }
                _ => false,
            };
            match found {
                _ if ours => journal.left = !remove_old(docker, journal).await,
                Ok(Some(one)) if one.image.as_deref() != Some(new) => {
                    eprintln!("Another container has the name, so the old one is kept.");
                }
                // Gone, not starting or not to be looked at since it
                // arrived: back to the old one, while there is one.
                _ if !old_is_gone(docker, journal).await => {
                    eprintln!("The new Ghostship isn't running: the old one goes back.");
                    journal.arrived = false;
                    journal.failed = Some(Ended::Failed);
                    return Next::On(Stage::PutBack);
                }
                // Nothing runs and there is nothing to go back to.
                _ => {
                    eprintln!("The old container is gone, so the new one stays.");
                    return Next::End(Ended::Stuck);
                }
            }
        }
    }
    if let Some(before) = &journal.before_previous
        && before != &journal.old_image
        && before != new
    {
        remove_image(docker, before).await;
    }
    Next::End(Ended::Updated)
}

/// Whether the container of this name runs something else than the old image.
async fn another_runs(docker: &Docker, journal: &Journal) -> bool {
    named(docker, &journal.name)
        .await
        .ok()
        .flatten()
        .is_some_and(|found| runs(&found) && found.image.as_deref() != Some(&journal.old_image))
}

/// Stops whatever runs, puts the state and the old version back, and starts it.
async fn put_back(data: &Path, docker: &Docker, journal: &mut Journal) -> Next {
    let why = journal.failed.unwrap_or(Ended::Failed);
    // Nothing to go back to: the new one stays, whatever it does.
    if old_is_gone(docker, journal).await {
        eprintln!("The old Ghostship's container is gone, so the new one stays.");
        return Next::End(Ended::Stuck);
    }
    let until = now() + PUT_BACK_SECONDS;
    loop {
        // A full disk or an engine that is restarting passes: all of it is
        // tried again. The last try starts the old one whatever else fails.
        let last = now() >= until;
        let Err(error) = old_again(data, docker, journal, last).await else {
            break;
        };
        eprintln!("The old Ghostship couldn't be put back: {error}");
        if last {
            return Next::End(Ended::Stuck);
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
    if let Some(new) = &journal.new_image
        && matches!(why, Ended::DidntStart | Ended::DidntReach)
    {
        super::refuse(data, new);
        remove_image(docker, new).await;
    }
    Next::End(why)
}

/// One try at it. With `last`, what fails besides the start itself is only
/// said.
async fn old_again(
    data: &Path,
    docker: &Docker,
    journal: &Journal,
    last: bool,
) -> Result<(), String> {
    let or_go_on = |done: Result<(), String>| match done {
        Err(why) if last => {
            eprintln!("{why}");
            Ok(())
        }
        done => done,
    };
    match &journal.runs {
        Runs::Quadlet { unit: name } => {
            if let Err(error) = unit(journal, name, ContainerAction::Stop).await {
                eprintln!("{error}");
            }
        }
        Runs::Container => new_gone(docker, journal, last).await?,
    }
    // Only a new one that was started can have changed the state.
    if journal.swapped > 0 {
        or_go_on(super::restore_state(data, now()))?;
    }
    let tagged = point(docker, journal, &journal.old_image).await;
    match &journal.runs {
        // The unit starts whatever the tag names: it has to name the old one.
        Runs::Quadlet { unit: name } => {
            tagged?;
            unit(journal, name, ContainerAction::Start).await?;
        }
        Runs::Container => {
            or_go_on(tagged)?;
            or_go_on(named_back(docker, journal).await)?;
            // Started first, and only then told to stay up.
            if !old_runs(docker, journal).await {
                docker
                    .start_container(&journal.old_id, None)
                    .await
                    .map_err(|error| error.to_string())?;
            }
            or_go_on(restart_policy(docker, &journal.old_id, policy(journal)).await)?;
        }
    }
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_secs(3)).await;
        if old_runs(docker, journal).await {
            return Ok(());
        }
    }
    Err("the old version isn't running again".to_string())
}

async fn old_runs(docker: &Docker, journal: &Journal) -> bool {
    match journal.runs {
        Runs::Quadlet { .. } => running_on(docker, &journal.name, &journal.old_image)
            .await
            .is_some(),
        // By its id: it counts also where its name couldn't be given back.
        Runs::Container => docker
            .inspect_container(&journal.old_id, None)
            .await
            .is_ok_and(|found| runs(&found)),
    }
}

/// Whether the engine says the old container doesn't exist (a quadlet's unit
/// makes a new one at every start, so it never counts there).
async fn old_is_gone(docker: &Docker, journal: &Journal) -> bool {
    use bollard::errors::Error::DockerResponseServerError as Answered;
    journal.runs == Runs::Container
        && matches!(
            docker.inspect_container(&journal.old_id, None).await,
            Err(Answered {
                status_code: 404,
                ..
            })
        )
}

/// The one made from the new image goes. One that can't be removed must at
/// least not run beside the old one. Never where there is no old one: that
/// would leave the host without Ghostship. With `last`, a new one the engine
/// can't describe (the old one it can) no longer holds up the old one.
pub(super) async fn new_gone(docker: &Docker, journal: &Journal, last: bool) -> Result<(), String> {
    if journal.runs == Runs::Container
        && let Err(error) = docker.inspect_container(&journal.old_id, None).await
    {
        return Err(format!(
            "the old container can't be looked at, so the new one stays: {error}"
        ));
    }
    super::host::clear_wreck(docker, &journal.name).await;
    // Only that one: another container that took the name meanwhile is not
    // ours to remove.
    let found = match named(docker, &journal.name).await {
        Ok(found) => found,
        Err(why) if last => {
            eprintln!("{why}");
            None
        }
        Err(why) => return Err(why),
    };
    let Some(found) = found else {
        return Ok(());
    };
    if found.image != journal.new_image {
        return Ok(());
    }
    let Some(id) = found.id.filter(|id| *id != journal.old_id) else {
        return Ok(());
    };
    let force = RemoveContainerOptionsBuilder::new()
        .v(false)
        .force(true)
        .build();
    let Err(error) = docker.remove_container(&id, Some(force)).await else {
        return Ok(());
    };
    eprintln!("The new container couldn't be removed: {error}");
    if let Err(why) = restart_policy(docker, &id, never()).await {
        eprintln!("{why}");
    }
    let stop = StopContainerOptionsBuilder::new().t(30).build();
    if let Err(error) = docker.stop_container(&id, Some(stop)).await
        && docker
            .inspect_container(&id, None)
            .await
            .is_ok_and(|found| runs(&found))
    {
        return Err(format!("the new container couldn't be stopped: {error}"));
    }
    Ok(())
}

async fn named_back(docker: &Docker, journal: &Journal) -> Result<(), String> {
    let old = docker
        .inspect_container(&journal.old_id, None)
        .await
        .map_err(|error| error.to_string())?;
    if old.name.unwrap_or_default().trim_start_matches('/') == journal.name {
        return Ok(());
    }
    docker
        .rename_container(
            &journal.old_id,
            RenameContainerOptionsBuilder::new()
                .name(&journal.name)
                .build(),
        )
        .await
        .map_err(|error| format!("the old container couldn't be named back: {error}"))
}
