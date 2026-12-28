//! Answers to the container requests of C1 and C5 (details, live use,
//! storage, removal, log search, pods). The work is the engine crate's;
//! this checks the machine's allow words and hands it what only Ghostship
//! knows: the socket, the quadlet folders, systemd's bus, its own id.

use std::path::Path;

use bollard::Docker;
use ghostship_engine::storage::{self, QuadletNames};
use ghostship_proto::stacks::powers::Limits;
use ghostship_proto::{FromGhostship, ToGhostship};

use crate::config::Settings;

/// How long one of these requests may take (removal goes one item at a
/// time; a log search reads up to 16 MiB).
pub const TIME_LIMIT_SECONDS: u64 = 120;

fn refused(id: u64, why: impl Into<String>) -> Vec<FromGhostship> {
    vec![FromGhostship::Result {
        id,
        ok: false,
        message: why.into(),
    }]
}

fn allows(allowed: &[String], word: &str) -> Result<(), String> {
    if allowed.iter().any(|given| given == word) {
        Ok(())
    } else {
        Err(format!("this machine doesn't allow \"{word}\""))
    }
}

/// The names quadlets give, from the host's quadlet folders and, when
/// Ghostship may reach systemd, the units it generated; joined. Without
/// folders and without systemd, `folders_known` is false (on Podman every
/// volume is then kept).
pub async fn quadlet_names(settings: &Settings) -> QuadletNames {
    let folders = settings.quadlets.clone();
    let from_files = if folders.is_empty() {
        QuadletNames::default()
    } else {
        tokio::task::spawn_blocking(move || {
            storage::quadlet_names(&crate::inventory::quadlet_contents(&folders))
        })
        .await
        .unwrap_or_default()
    };
    let from_systemd = match &settings.systemd {
        Some(address) => match ghostship_engine::systemd::connect(address).await {
            Ok(bus) => storage::quadlet_names_from_systemd(&bus).await,
            Err(_) => None,
        },
        None => None,
    };
    from_systemd.map_or(from_files.clone(), |found| from_files.join(found))
}

/// The answers to one of [`ToGhostship::Inspect`], `ContainerStats`,
/// `Storage`, `Prune`, `LogsRange`, `Pods`, `PodAction` or `ContainerChange`, in the order to
/// send them; any other request is not this module's (nothing). `allowed`:
/// what the machine allows now.
pub async fn answer(
    docker: &Docker,
    settings: &Settings,
    allowed: &[String],
    own_id: &str,
    asked: ToGhostship,
) -> Vec<FromGhostship> {
    let Some(id) = asked.id() else {
        return Vec::new();
    };
    match work(docker, settings, allowed, own_id, asked).await {
        Ok(answers) => answers,
        Err(why) => refused(id, why),
    }
}

async fn work(
    docker: &Docker,
    settings: &Settings,
    allowed: &[String],
    own_id: &str,
    asked: ToGhostship,
) -> Result<Vec<FromGhostship>, String> {
    use ghostship_engine::{containers, inspect, logs, pods, usage};
    let socket = Path::new(&settings.socket);
    match asked {
        ToGhostship::Inspect(asked) => {
            let target = containers::find(docker, &asked.container).await?;
            if let Some(why) = inspect::inspect_refusal(&target, allowed) {
                return Err(why);
            }
            let unit = quadlet_unit(settings, &target).await;
            let console = allowed
                .iter()
                .any(|word| word == ghostship_proto::reveal::WORD);
            let details = inspect::inspect(docker, &target, own_id, unit, console).await?;
            Ok(vec![FromGhostship::Inspected {
                id: asked.id,
                details: Box::new(details),
            }])
        }
        ToGhostship::RawInspect(asked) => {
            let target = containers::find(docker, &asked.container).await?;
            if let Some(why) = inspect::inspect_refusal(&target, allowed) {
                return Err(why);
            }
            let (json, cut) = ghostship_engine::raw_inspect::raw(docker, &target, own_id).await?;
            Ok(vec![FromGhostship::RawInspected {
                id: asked.id,
                json,
                cut,
            }])
        }
        ToGhostship::Reveal(asked) => {
            use ghostship_engine::reveal;
            let target = containers::find(docker, &asked.container).await?;
            if let Some(why) = reveal::refusal(&target, allowed, own_id, &asked.name) {
                return Err(why);
            }
            let value = reveal::reveal(docker, &target, asked.kind, &asked.name).await?;
            Ok(vec![FromGhostship::Revealed {
                id: asked.id,
                value,
            }])
        }
        ToGhostship::Processes(asked) => {
            let target = containers::find(docker, &asked.container).await?;
            if let Some(why) = ghostship_engine::processes::refusal(&target, allowed) {
                return Err(why);
            }
            let list = ghostship_engine::processes::top(docker, &target).await?;
            Ok(vec![FromGhostship::Processes { id: asked.id, list }])
        }
        ToGhostship::StorageCreate(asked) => {
            // A volume that is a folder of the machine: never through a link,
            // and never Ghostship's own data.
            if let ghostship_proto::storage_create::Made::Volume(volume) = &asked.made {
                let devices = volume
                    .options
                    .iter()
                    .filter(|(key, _)| key == "device")
                    .map(|(_, value)| value.as_str());
                if let Some(why) = crate::stack_change::folder_link(
                    devices.clone(),
                    allowed,
                    &settings.stack_bind_roots,
                ) {
                    return Err(why);
                }
                let own = crate::own_data::read(settings, Some(docker), own_id).await;
                let powers = Limits::new(allowed, &settings.stack_bind_roots).powers;
                if let Some(why) = own.device_refusal(devices, powers) {
                    return Err(why);
                }
            }
            let said = ghostship_engine::storage_create::make(
                docker,
                &asked,
                allowed,
                &settings.stack_bind_roots,
            )
            .await?;
            Ok(vec![FromGhostship::Result {
                id: asked.id,
                ok: true,
                message: said,
            }])
        }
        ToGhostship::Events(asked) => {
            allows(allowed, ghostship_proto::events::WORD)?;
            let (events, cut) = ghostship_engine::events::read(docker, &asked).await?;
            Ok(vec![FromGhostship::Events {
                id: asked.id,
                events,
                cut,
            }])
        }
        ToGhostship::EngineInfo(asked) => {
            allows(allowed, ghostship_proto::engine_info::WORD)?;
            let info = ghostship_engine::engine_info::read(docker).await?;
            Ok(vec![FromGhostship::EngineInfo {
                id: asked.id,
                info: Box::new(info),
            }])
        }
        ToGhostship::ContainerStats(asked) => {
            allows(allowed, "containers")?;
            let target = containers::find(docker, &asked.container).await?;
            let live = usage::live(docker, &target).await?;
            Ok(vec![FromGhostship::ContainerStats { id: asked.id, live }])
        }
        ToGhostship::Storage(asked) => {
            allows(allowed, "containers")?;
            let names = quadlet_names(settings).await;
            let podman = ghostship_engine::update::is_podman(docker).await;
            let pages = storage::report(
                docker,
                socket,
                &names,
                podman,
                own_id,
                asked.id,
                asked.at,
                asked.container_sizes,
            )
            .await?;
            Ok(pages.into_iter().map(FromGhostship::Storage).collect())
        }
        ToGhostship::Prune(asked) => {
            if let Some(why) = storage::prune_refusal(&asked.what, allowed) {
                return Err(why);
            }
            let names = quadlet_names(settings).await;
            let podman = ghostship_engine::update::is_podman(docker).await;
            let done = storage::prune(docker, socket, &names, podman, own_id, allowed, &asked.what)
                .await?;
            eprintln!(
                "Bottleship asked to remove unused {:?}: removed {}, kept {}",
                asked.what,
                done.removed.len(),
                done.kept.len()
            );
            Ok(vec![FromGhostship::Pruned {
                id: asked.id,
                removed: done.removed,
                kept: done.kept,
                freed: done.freed,
            }])
        }
        ToGhostship::LogsRange(asked) => {
            let target = containers::find(docker, &asked.container).await?;
            if let Some(why) = logs::range_refusal(&target, allowed, own_id, &asked) {
                return Err(why);
            }
            let pages = logs::logs_range(docker, &target, &asked).await?;
            Ok(pages.into_iter().map(FromGhostship::LogsPage).collect())
        }
        ToGhostship::Pods(asked) => {
            allows(allowed, "pods")?;
            if !ghostship_engine::update::is_podman(docker).await {
                return Err("pods are a Podman thing: this machine runs Docker".to_owned());
            }
            let mut found = pods::pods(socket).await?;
            found.truncate(ghostship_proto::podman::MAX_PODS);
            Ok(vec![FromGhostship::Pods {
                id: asked.id,
                pods: found,
            }])
        }
        ToGhostship::ContainerChange(asked) => {
            use ghostship_engine::changes;
            let target = containers::find(docker, &asked.container).await?;
            if let Some(why) = changes::refusal(&target, &asked.change, allowed, own_id) {
                return Err(why);
            }
            // A name a remembered volume belongs to isn't taken by rename.
            if let ghostship_proto::ContainerChange::Rename { to } = &asked.change
                && let Some(why) = ghostship_engine::create::name_refusal(
                    &settings.data,
                    to,
                    allowed.iter().any(|word| word == "stack_powers"),
                )?
            {
                return Err(why);
            }
            // Held for the change: an update or another action can't start
            // on it meanwhile.
            let Some(_claim) = ghostship_engine::update::Claim::take(&target) else {
                return Err(format!(
                    "{} is busy (being updated, or another action): try again shortly",
                    target.name
                ));
            };
            let done = changes::make(docker, &target, &asked.change).await?;
            eprintln!(
                "Bottleship asked to {} {}: done",
                asked.change.word(),
                asked.container.chars().take(64).collect::<String>()
            );
            Ok(vec![FromGhostship::Result {
                id: asked.id,
                ok: true,
                message: done,
            }])
        }
        ToGhostship::PodAction(asked) => {
            let bus = match &settings.systemd {
                Some(address) => ghostship_engine::systemd::connect(address).await.ok(),
                None => None,
            };
            pods::act_on_pod(
                docker,
                socket,
                bus.as_ref(),
                &asked.pod,
                asked.action,
                allowed,
                own_id,
            )
            .await?;
            eprintln!(
                "Bottleship asked to {} the pod {}: done",
                asked.action.word(),
                asked.pod.chars().take(64).collect::<String>()
            );
            Ok(vec![FromGhostship::Result {
                id: asked.id,
                ok: true,
                message: format!("{} {}", asked.action.word(), asked.pod),
            }])
        }
        ToGhostship::PodCreate(asked) => {
            if !ghostship_engine::update::is_podman(docker).await {
                return Err("only Podman has pods".to_string());
            }
            let said = pods::create(socket, &asked, allowed).await?;
            Ok(vec![FromGhostship::Result {
                id: asked.id,
                ok: true,
                message: said,
            }])
        }
        _ => Ok(Vec::new()),
    }
}

/// The checked systemd unit of a quadlet container, for its details.
async fn quadlet_unit(
    settings: &Settings,
    target: &ghostship_engine::containers::Target,
) -> Option<String> {
    if !ghostship_engine::containers::is_quadlet(target) {
        return None;
    }
    let bus = ghostship_engine::systemd::connect(settings.systemd.as_deref()?)
        .await
        .ok()?;
    ghostship_engine::systemd::unit_for(&bus, &target.name, &target.labels)
        .await
        .ok()
        .map(|quadlet| quadlet.unit)
}

/// An images request other than a pull (C5 Task 9), already checked for
/// its word and values.
pub async fn images(
    docker: &Docker,
    settings: &Settings,
    allowed: &[String],
    own_id: &str,
    asked: ghostship_proto::images::ImagesRequest,
) -> FromGhostship {
    use ghostship_engine::images as work;
    use ghostship_proto::images::{ImageAct, ImagesDone};
    let id = asked.id;
    let data = settings.data.as_path();
    // The names that stay on their images, for the three acts that can
    // move one. None are held where Bottleship may write stacks with any
    // power: it can run any image there as it likes.
    let moves_a_name = matches!(
        asked.act,
        ImageAct::Tag { .. } | ImageAct::Commit { .. } | ImageAct::ImportEnd { .. }
    );
    let named = if ghostship_proto::stacks::powers::writes_stacks(allowed) || !moves_a_name {
        None
    } else {
        if let Some(address) = settings.systemd.as_deref()
            && let Ok(bus) = crate::systemd::connect(address).await
        {
            work::forget_gone(data, &bus).await;
        }
        let mut named = crate::stacks::image_names(settings);
        match work::names_seen(data) {
            Ok(seen) => named.extend(seen),
            // The remembered names can't be read: no name is moved.
            Err(message) => {
                return FromGhostship::Result {
                    id,
                    ok: false,
                    message,
                };
            }
        }
        Some(named)
    };
    let named = named.as_deref();
    let said = |done: Result<String, String>| match done {
        Ok(message) => FromGhostship::Result {
            id,
            ok: true,
            message,
        },
        Err(message) => FromGhostship::Result {
            id,
            ok: false,
            message,
        },
    };
    let done = |done: Result<ImagesDone, String>| match done {
        Ok(done) => FromGhostship::Images { id, done },
        Err(message) => FromGhostship::Result {
            id,
            ok: false,
            message,
        },
    };
    match asked.act {
        ImageAct::Pull { .. } => said(Err("a pull is answered on its own".to_string())),
        ImageAct::Tag { source, target } => said(work::tag(docker, &source, &target, named).await),
        ImageAct::Commit {
            container,
            image,
            comment,
        } => {
            let found = ghostship_engine::containers::find(docker, &container).await;
            said(match found {
                Ok(target) => work::commit(docker, &target, own_id, &image, &comment, named).await,
                Err(why) => Err(why),
            })
        }
        ImageAct::Search { term } => done(work::search(docker, &term).await.map(ImagesDone::Found)),
        ImageAct::ExportStart { image, export } => done(
            work::export_start(docker, data, &image, &export)
                .await
                .map(|size| ImagesDone::Export { size }),
        ),
        ImageAct::ExportPage { export, offset } => done(
            work::export_page(data, &export, offset)
                .await
                .map(|(page, last)| ImagesDone::Page {
                    data: ghostship_proto::terminal::encode(&page),
                    last,
                }),
        ),
        ImageAct::End { name } => {
            work::end_asked(data, &name).await;
            said(Ok("done".to_string()))
        }
        ImageAct::ImportStart { size, import } => said(
            work::import_start(data, &import, size)
                .await
                .map(|()| "ready".to_string()),
        ),
        ImageAct::ImportPage {
            import,
            offset,
            data: page,
        } => {
            let Some(bytes) =
                ghostship_proto::terminal::decode(&page, ghostship_proto::images::PAGE_BYTES)
            else {
                return said(Err("that page isn't readable".to_string()));
            };
            said(
                work::import_page(data, &import, offset, &bytes)
                    .await
                    .map(|()| "taken".to_string()),
            )
        }
        ImageAct::ImportEnd { import } => {
            said(work::import_end(docker, data, &import, named).await)
        }
    }
}

/// What the machine's own log says a request to copy an app's file asked
/// for; `None` for the pages of a copy and its end.
pub fn copy_asked(act: &ghostship_proto::app_files::AppFilesAct) -> Option<String> {
    use ghostship_proto::app_files::{AppFilesAct, Part};
    let AppFilesAct::Start {
        container,
        app,
        part,
        ..
    } = act
    else {
        return None;
    };
    let what = match part {
        Part::File => "file",
        Part::Log => "newest changes",
    };
    Some(format!(
        "copy {}'s {what} from {container}, to import it",
        app.word()
    ))
}

/// How it ended, for the same line.
pub fn copy_outcome(answer: &FromGhostship) -> String {
    use ghostship_proto::app_files::AppFilesDone;
    match answer {
        FromGhostship::AppFiles {
            done: AppFilesDone::Ready { size },
            ..
        } => format!("done ({size} bytes)"),
        FromGhostship::AppFiles {
            done: AppFilesDone::Missing,
            ..
        } => "it isn't there".to_string(),
        FromGhostship::Result {
            ok: false, message, ..
        } => format!("refused ({message})"),
        _ => "done".to_string(),
    }
}

/// A request about an app's file, already checked.
pub async fn app_files(
    docker: &bollard::Docker,
    data: &Path,
    asked: ghostship_proto::app_files::AppFilesRequest,
) -> FromGhostship {
    use ghostship_proto::app_files::{AppFilesAct, AppFilesDone};
    let id = asked.id;
    let done = match asked.act {
        AppFilesAct::Start {
            container,
            app,
            part,
            copy,
        } => ghostship_engine::app_files::start(docker, data, &container, app, part, &copy)
            .await
            .map(|size| size.map_or(AppFilesDone::Missing, |size| AppFilesDone::Ready { size })),
        AppFilesAct::Page { copy, offset } => {
            ghostship_engine::images::export_page(data, &copy, offset)
                .await
                .map(|(page, last)| AppFilesDone::Page {
                    data: ghostship_proto::terminal::encode(&page),
                    last,
                })
        }
        AppFilesAct::End { copy } => {
            ghostship_engine::images::end(data, &copy).await;
            return FromGhostship::Result {
                id,
                ok: true,
                message: "done".to_string(),
            };
        }
    };
    match done {
        Ok(done) => FromGhostship::AppFiles { id, done },
        Err(message) => FromGhostship::Result {
            id,
            ok: false,
            message,
        },
    }
}

/// A custom templates request (C5 Task 14), already checked.
pub fn templates(
    data: &Path,
    asked: ghostship_proto::custom_templates::TemplatesRequest,
) -> FromGhostship {
    use ghostship_engine::custom_templates as work;
    use ghostship_proto::custom_templates::{TemplateAct, TemplatesDone};
    let id = asked.id;
    let said = |done: Result<String, String>| match done {
        Ok(message) => FromGhostship::Result {
            id,
            ok: true,
            message,
        },
        Err(message) => FromGhostship::Result {
            id,
            ok: false,
            message,
        },
    };
    match asked.act {
        TemplateAct::List => FromGhostship::Templates {
            id,
            done: TemplatesDone::Listed(work::list(data)),
        },
        TemplateAct::Read { key } => match work::read(data, &key) {
            Ok(text) => FromGhostship::Templates {
                id,
                done: TemplatesDone::Text(text),
            },
            Err(message) => FromGhostship::Result {
                id,
                ok: false,
                message,
            },
        },
        TemplateAct::Write { key, text } => said(work::write(data, &key, &text)),
        TemplateAct::Remove { key } => said(work::remove(data, &key)),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn prune_volumes_is_host_only() {
        assert!(crate::config::HOST_ONLY.contains(&"prune_volumes"));
        assert!(!crate::config::HOST_ONLY.contains(&"prune"));
        for word in ["inspect", "prune", "prune_volumes", "pods", "remove"] {
            assert!(crate::config::KNOWN.contains(&word), "{word}");
        }
        assert!(
            crate::config::KNOWN.len() <= 64,
            "allow words are a 64-bit set"
        );
    }

    #[test]
    fn each_copy_of_an_apps_file_gets_one_line_in_the_log() {
        use ghostship_proto::app_files::{App, AppFilesAct, AppFilesDone, Part};
        let copy = "0123456789abcdef0123456789abcdef".to_string();
        let start = |part| AppFilesAct::Start {
            container: "kuma".into(),
            app: App::UptimeKuma,
            part,
            copy: copy.clone(),
        };
        let said = copy_asked(&start(Part::File)).unwrap();
        assert_eq!(said, "copy uptime_kuma's file from kuma, to import it");
        assert!(
            copy_asked(&start(Part::Log))
                .unwrap()
                .contains("newest changes")
        );
        let page = AppFilesAct::Page {
            copy: copy.clone(),
            offset: 0,
        };
        assert_eq!(copy_asked(&page), None);
        assert_eq!(copy_asked(&AppFilesAct::End { copy }), None);

        let done = |done| copy_outcome(&FromGhostship::AppFiles { id: 1, done });
        assert_eq!(done(AppFilesDone::Ready { size: 5 }), "done (5 bytes)");
        assert_eq!(done(AppFilesDone::Missing), "it isn't there");
        let refused = FromGhostship::Result {
            id: 1,
            ok: false,
            message: "kuma isn't that app".into(),
        };
        assert_eq!(copy_outcome(&refused), "refused (kuma isn't that app)");
    }

    #[test]
    fn words_are_checked() {
        assert_eq!(
            allows(&["logs".to_owned()], "pods"),
            Err("this machine doesn't allow \"pods\"".to_owned())
        );
        assert_eq!(allows(&["pods".to_owned()], "pods"), Ok(()));
    }
}
