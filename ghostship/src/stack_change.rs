//! Changing stacks (C3): writes and actions, in the order the spec pins.
//! A write that removes files stops their units first; then the files are
//! written (inside the stack's folder only); then, when deploying, systemd
//! reloads, each unit is checked (a refused file puts the last version
//! back), and the top units start. Every request is checked against the
//! allow list as it is now; `stack_write` is the host's alone to give.

use ghostship_engine::progress::Tracker;
use ghostship_proto::progress::Step;
use std::collections::BTreeMap;
use std::path::PathBuf;

use ghostship_engine::stacks::{FoundFile, StackFolder, find_files, read_files};
use ghostship_engine::stacks_deploy::{
    ReloadLimit, Systemd, act_on_units, foreign_unit, refused_files, refused_words, reload,
    systemd_clash, top_units, units_of, units_of_removed,
};
use ghostship_engine::stacks_write::{
    Files, NOT_KEPT, previous_dir, remove_stack_files, same_as_seen, undo_stack, write_stack,
};
use ghostship_engine::taken::{self, Claim, Holders, Podman, kind_word};
use ghostship_proto::ContainerAction;
use ghostship_proto::hostwatch::WatchedFile;
use ghostship_proto::protected::is_protected_image;
use ghostship_proto::stacks::check::{
    Refusal, check_compose_files, check_quadlet_files, clashes, file_name_ok, names_overlap,
    stack_name_ok, stack_name_reserved,
};
use ghostship_proto::stacks::files::{
    Named, converted_from, fetched_at_start, file_kind, images, marked_protected, named, stem,
    unit_names,
};
use ghostship_proto::stacks::powers::{Limits, bind_sources, normalise};
use ghostship_proto::stacks::{
    FolderRole, MAX_OUTPUT_LINES, StackActRequest, StackAction, StackDone, StackFile, StackKind,
    StackPlace, StackWriteRequest,
};

use crate::config::Settings;

/// What a change needs besides the request.
pub struct Ways<'a, S: Systemd, N: Holders> {
    pub settings: &'a Settings,
    pub allowed: &'a [String],
    /// systemd's bus, when `GHOSTSHIP_SYSTEMD` is set and answered.
    pub sd: Option<&'a S>,
    pub limit: &'a mut ReloadLimit,
    pub rootless: bool,
    /// The key of the files' hashes (the inventory's).
    pub key: &'a [u8],
    /// The engine, for compose stacks (run through the Docker helper).
    pub docker: Option<&'a bollard::Docker>,
    /// Who holds a container or pod name: asked before a quadlet file is
    /// written or started.
    pub names: &'a N,
    /// Where a deploy says what it is doing (#686).
    pub progress: Tracker,
}

impl<S: Systemd, N: Holders> Ways<'_, S, N> {
    /// What this machine allows a stack's files, as it is now.
    fn limits(&self, place: &StackPlace) -> Limits {
        Limits::new(self.allowed, &self.settings.stack_bind_roots).for_stack(&place.name)
    }
}

/// Whether a unit's source path is a file of this stack: exactly
/// `<host stacks folder>/<stack>/<file>`, plain. Without
/// `GHOSTSHIP_STACKS_HOST`, only the two standard folders:
/// `/etc/containers/systemd/bottleship` (rootful) and
/// `<home>/.config/containers/systemd/bottleship` (rootless), with the home
/// `/root`, `/home/<user>` or `/var/home/<user>`.
pub fn stack_source(settings: &Settings, place: &StackPlace, source: &str) -> bool {
    if normalise(source).as_deref() != Some(source) || !source.starts_with('/') {
        return false;
    }
    let Some((dir, file)) = source.rsplit_once('/') else {
        return false;
    };
    if !file_name_ok(file, place.kind) {
        return false;
    }
    match settings.stacks_host.get(usize::from(place.folder)) {
        Some(host) => dir == format!("{host}/{}", place.name),
        None => standard_stack_dir(dir, &place.name),
    }
}

fn standard_stack_dir(dir: &str, name: &str) -> bool {
    if dir == format!("/etc/containers/systemd/bottleship/{name}") {
        return true;
    }
    let Some(home) = dir.strip_suffix(&format!("/.config/containers/systemd/bottleship/{name}"))
    else {
        return false;
    };
    let user = |rest: &str| !rest.is_empty() && !rest.contains('/');
    home == "/root"
        || home.strip_prefix("/home/").is_some_and(user)
        || home.strip_prefix("/var/home/").is_some_and(user)
}

/// The stack's files as a map, for the marks.
fn as_files(files: &[StackFile]) -> Files {
    files
        .iter()
        .map(|file| (file.name.clone(), file.text.clone().into_bytes()))
        .collect()
}

/// Runs `docker compose` for a compose stack through the locked-down
/// helper (Docker only: on Podman, compose stacks are converted to
/// quadlets). `(ok, words, output)`.
pub async fn compose_run(
    docker: Option<&bollard::Docker>,
    settings: &Settings,
    folder: &std::path::Path,
    place: &StackPlace,
    verb: ghostship_engine::compose::ComposeVerb,
    progress: &Tracker,
) -> (bool, String, Vec<String>) {
    let Some(docker) = docker else {
        return (
            false,
            "the container engine can't be reached".to_string(),
            Vec::new(),
        );
    };
    if ghostship_engine::update::is_podman(docker).await {
        return (
            false,
            "On Podman, convert compose stacks to quadlets.".to_string(),
            Vec::new(),
        );
    }
    let dir = folder.join(&place.name);
    // Never run as another compose project: down or up --remove-orphans
    // would take its containers.
    let containers = crate::stacks::placed(docker).await;
    if let Some(project) =
        crate::stacks::project_clash(&containers, &place.name, &dir.to_string_lossy())
    {
        return (
            false,
            format!(
                "a compose project named \"{project}\" already runs on this machine outside this stack, so nothing was run; pick another stack name"
            ),
            Vec::new(),
        );
    }
    let socket = std::path::PathBuf::from(settings.socket.trim_start_matches("unix://"));
    let gid = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&socket).ok().map(|meta| meta.gid())
    };
    let config = ghostship_engine::compose::helper_config(&dir, &place.name, verb, &socket, gid);
    if verb == ghostship_engine::compose::ComposeVerb::Up {
        progress.plan(&[Step::Downloading, Step::Starting]);
    }
    let again = ghostship_engine::compose::without_every_profile(&config);
    let run = |config| ghostship_engine::compose::run_helper(docker, &place.name, config, progress);
    match run(config).await {
        Ok(output) => (true, "Done.".to_string(), output),
        Err((why, first)) => match again {
            None => (false, why, first),
            // The first run's lines too: they say what Compose found wrong.
            Some(config) => match run(config).await {
                Ok(second) => (
                    true,
                    format!("Done. {PROFILES_MAY_RUN}"),
                    both_outputs(first, second),
                ),
                Err((why, second)) => (false, why, both_outputs(first, second)),
            },
        },
    }
}

/// Two runs' lines within an answer's limit, neither crowding the other out.
fn both_outputs(mut first: Vec<String>, mut second: Vec<String>) -> Vec<String> {
    let room = MAX_OUTPUT_LINES.saturating_sub(first.len());
    let of_second = second.len().min(room.max(MAX_OUTPUT_LINES / 2));
    first.drain(..first.len().saturating_sub(MAX_OUTPUT_LINES - of_second));
    second.drain(..second.len() - of_second);
    first.append(&mut second);
    first
}

/// Said when a Stop or a Down worked only for the profiles that are on.
const PROFILES_MAY_RUN: &str = "Containers of profiles that aren't on may still run.";

fn done(id: u64, ok: bool, message: impl Into<String>) -> StackDone {
    StackDone {
        id,
        ok,
        message: message.into(),
        watched: Vec::new(),
        summary: None,
        output: Vec::new(),
    }
}

/// The folder a place is in, only one of Ghostship's own.
pub fn own_folder(settings: &Settings, place: &StackPlace) -> Result<PathBuf, String> {
    if !stack_name_ok(&place.name) {
        return Err(format!(
            "\"{}\" isn't a stack name Bottleship uses: lower-case letters, digits, - and _",
            place.name
        ));
    }
    if stack_name_reserved(&place.name) {
        return Err(format!(
            "\"{}\" is kept for the machine's own services; pick another stack name",
            place.name
        ));
    }
    let list: Vec<PathBuf> = match place.role {
        FolderRole::Stacks => settings.stacks.clone(),
        FolderRole::ComposeStacks => settings.compose_stacks.iter().cloned().collect(),
        FolderRole::Quadlets | FolderRole::Compose => {
            return Err(
                "Bottleship only changes stacks in its own folders; move this one into a stacks folder to change it"
                    .to_string(),
            );
        }
    };
    let expected = match place.role {
        FolderRole::Stacks => StackKind::Quadlet,
        _ => StackKind::Compose,
    };
    if place.kind != expected {
        return Err("that kind of stack isn't kept in that folder".to_string());
    }
    list.get(usize::from(place.folder))
        .cloned()
        .ok_or_else(|| "that folder isn't one this machine names".to_string())
}

/// Where host watch sees a file of a stack in Ghostship's own folders:
/// stacks folders as quadlet folders 4 to 7, the compose stacks folder as
/// compose folder 4.
pub fn watched_path(place: &StackPlace, file: &str) -> String {
    match place.role {
        FolderRole::ComposeStacks => format!("compose/4/{}/{file}", place.name),
        _ => format!(
            "quadlets/{}/{}/{file}",
            4 + u16::from(place.folder),
            place.name
        ),
    }
}

fn hash_with(key: &[u8]) -> impl Fn(&[u8]) -> String + '_ {
    move |bytes: &[u8]| crate::inventory::keyed_hash(key, bytes)
}

fn current(settings: &Settings, place: &StackPlace) -> Vec<StackFile> {
    read_files(&crate::stacks::folders(settings), place).unwrap_or_default()
}

/// A stack holding Ghostship, Bottleship or Caddy, or marked protected.
pub fn is_protected(files: &[StackFile]) -> bool {
    files.iter().any(|file| {
        let kind = file_kind(&file.name).unwrap_or("");
        marked_protected(kind, &file.text)
            || images(kind, &file.text)
                .iter()
                .any(|image| is_protected_image(image))
    })
}

/// Every quadlet file outside this stack, by name, and where it is.
/// Another stack, in any folder Ghostship knows, whose name overlaps this
/// new one's ([`names_overlap`]).
fn overlapping_stack(settings: &Settings, place: &StackPlace) -> Option<String> {
    let (files, _) = find_files(&crate::stacks::folders(settings), &|_: &[u8]| String::new());
    files
        .into_iter()
        .filter(|file| {
            !(file.role == place.role
                && file.folder == place.folder
                && file.dir.as_deref() == Some(place.name.as_str()))
        })
        .filter_map(|file| file.dir)
        .find(|other| names_overlap(other, &place.name))
}

fn other_quadlets(settings: &Settings, place: &StackPlace) -> Vec<(String, String)> {
    other_files(settings, place)
        .into_iter()
        .map(|file| {
            let shown = shown_place(&file);
            (file.name, shown)
        })
        .collect()
}

fn other_files(settings: &Settings, place: &StackPlace) -> Vec<FoundFile> {
    let folders: Vec<StackFolder> = crate::stacks::folders(settings)
        .into_iter()
        .filter(|folder| matches!(folder.role, FolderRole::Quadlets | FolderRole::Stacks))
        .collect();
    let (files, _) = find_files(&folders, &|_: &[u8]| String::new());
    files
        .into_iter()
        .filter(|file| {
            !(file.role == place.role
                && file.folder == place.folder
                && file.dir.as_deref() == Some(place.name.as_str()))
        })
        .collect()
}

fn shown_place(file: &FoundFile) -> String {
    let role = match file.role {
        FolderRole::Stacks => "stacks folder",
        _ => "quadlet folder",
    };
    match &file.dir {
        Some(dir) => format!("{role} {}, {dir}", file.folder),
        None => format!("{role} {}", file.folder),
    }
}

/// The names every other stack's files ask for, each with where its file is.
fn other_names(settings: &Settings, place: &StackPlace) -> Vec<(Named, String)> {
    let mut folders: BTreeMap<String, Vec<StackFile>> = BTreeMap::new();
    for file in other_files(settings, place) {
        folders
            .entry(shown_place(&file))
            .or_default()
            .push(StackFile {
                name: file.name,
                text: file.text,
            });
    }
    folders
        .into_iter()
        .flat_map(|(shown, files)| {
            named(&files)
                .into_iter()
                .map(move |name| (name, shown.clone()))
        })
        .collect()
}

/// Why two files would ask for one name: two of this stack as it will be,
/// or one this request brings in and a file of another stack.
fn shared_name(
    settings: &Settings,
    place: &StackPlace,
    was: &[Named],
    after: &[Named],
) -> Option<String> {
    let same = |one: &Named, other: &Named| one.pod == other.pod && one.name == other.name;
    for (index, asked) in after.iter().enumerate() {
        if let Some(other) = after
            .iter()
            .take(index)
            .find(|other| other.file != asked.file && asked.known() && same(other, asked))
        {
            let kind = kind_word(asked.pod);
            return Some(format!(
                "{} and {} both ask for the {kind} name \"{}\", and each would replace the other's {kind}. Pick another name for one of them.",
                other.file, asked.file, asked.name
            ));
        }
    }
    let others = other_names(settings, place);
    after
        .iter()
        .filter(|asked| asked.known() && !was.contains(asked))
        .find_map(|asked| {
            let (other, shown) = others.iter().find(|(other, _)| same(other, asked))?;
            let kind = kind_word(asked.pod);
            Some(format!(
                "{}: {} ({shown}) asks for the {kind} name \"{}\" too, and each would replace the other's {kind}. Pick another name.",
                asked.file, other.file, asked.name
            ))
        })
}

/// Why the names of the stack as it will be (`after`) aren't free for it: two
/// files ask for one, or something on the machine has one. `written`: the
/// only files this request writes, when it starts nothing; `None` when it
/// starts them all. A name new to the stack is asked about either way.
async fn names_refused<S: Systemd, N: Holders>(
    ways: &Ways<'_, S, N>,
    place: &StackPlace,
    was: &[StackFile],
    after: &[StackFile],
    written: Option<&[StackFile]>,
) -> Option<String> {
    let had = named(was);
    if let Some(why) = shared_name(ways.settings, place, &had, &named(after)) {
        return Some(why);
    }
    let asked: Vec<Claim> = claims(was, after)
        .into_iter()
        .filter(|claim| {
            written.is_none_or(|files| files.iter().any(|file| file.name == claim.by))
                || !had.iter().any(|name| {
                    name.file == claim.by && name.pod == claim.pod && name.name == claim.name
                })
        })
        .collect();
    taken::refusal(ways.names, &asked).await
}

/// What `files` ask of the engine.
fn claims(was: &[StackFile], files: &[StackFile]) -> Vec<Claim> {
    named(files)
        .into_iter()
        .filter(Named::known)
        .map(|asked| claim(was, files, asked))
        .collect()
}

/// One name a file of `files` asks for. `was`: the stack's files before
/// this request, whose units' containers and pods are the stack's to
/// replace: the file's own, and those of files that go.
fn claim(was: &[StackFile], files: &[StackFile], asked: Named) -> Claim {
    let mut units = vec![asked.unit];
    units.extend(
        units_of(was)
            .into_iter()
            .filter(|(file, _)| *file == asked.file || !files.iter().any(|kept| kept.name == *file))
            .map(|(_, unit)| unit),
    );
    let project = files
        .iter()
        .find(|file| file.name == asked.file)
        .and_then(|file| converted_from(&file.text));
    Claim {
        by: asked.file,
        pod: asked.pod,
        name: asked.name,
        units,
        project,
    }
}

/// Why the loaded units of `files` mustn't start: a name their files ask
/// for, or one their commands take over as systemd has them (drop-ins,
/// specifiers), is held by something else.
async fn held<S: Systemd, N: Holders>(
    names: &N,
    sd: &S,
    was: &[StackFile],
    files: &[StackFile],
) -> Option<String> {
    let mut asked = claims(was, files);
    for (file, unit) in units_of(files) {
        if !matches!(file_kind(&file), Some("container" | "pod")) {
            continue;
        }
        let taken = match sd.replaced_names(&unit).await {
            Ok(taken) => taken,
            Err(why) => {
                return Some(format!(
                    "{file}: Ghostship couldn't ask systemd which names {unit} takes ({why})."
                ));
            }
        };
        for (pod, name) in taken {
            if asked
                .iter()
                .any(|claim| claim.by == file && claim.pod == pod && claim.name == name)
            {
                continue;
            }
            let named = Named {
                file: file.clone(),
                unit: unit.clone(),
                pod,
                name,
            };
            asked.push(claim(was, files, named));
        }
    }
    taken::refusal(names, &asked).await
}

/// Deploys what is on disk now: reload, check every unit loaded (else put
/// the last version back) and every name free, start the top units. A failed
/// start puts back only with `put_back`. `was`: the files before this
/// request.
async fn deploy_now<S: Systemd, N: Holders>(
    ways: &mut Ways<'_, S, N>,
    folder: &std::path::Path,
    place: &StackPlace,
    put_back: bool,
    was: &[StackFile],
) -> (bool, String, Vec<String>) {
    let Some(sd) = ways.sd else {
        return (
            false,
            "systemd can't be reached on this machine".to_string(),
            Vec::new(),
        );
    };
    if let Err(why) = ready_to_run(ways.settings, &ways.limits(place), folder, place) {
        return (false, why, Vec::new());
    }
    if let Err(why) = reload(sd, ways.limit).await {
        return (false, why, Vec::new());
    }
    let files = current(ways.settings, place);
    let previous = previous_dir(&ways.settings.data, place);
    let hash = hash_with(ways.key);
    let refused = refused_files(sd, &files).await;
    if let Some(file) = refused.first() {
        let _ = undo_stack(folder, place, &previous, None, &hash);
        let _ = reload(sd, ways.limit).await;
        return (false, refused_words(file, ways.rootless), Vec::new());
    }
    let ours = |source: &str| stack_source(ways.settings, place, source);
    if let Some(unit) = foreign_unit(sd, &top_units(&files), &ours).await {
        return (
            false,
            format!("{unit} is made by a file outside this stack, so it wasn't started."),
            Vec::new(),
        );
    }
    // Again, now that systemd has the units: a name may have been taken
    // since the write was checked.
    if let Some(why) = held(ways.names, sd, was, &files).await {
        if files == was {
            return (false, format!("Nothing was started: {why}"), Vec::new());
        }
        let _ = undo_stack(folder, place, &previous, None, &hash);
        let _ = reload(sd, ways.limit).await;
        return (
            false,
            format!("Nothing was started, and the last version was put back: {why}"),
            Vec::new(),
        );
    }
    ways.progress.then(Step::Starting);
    ways.progress.step(Step::Starting);
    match act_on_units(sd, &top_units(&files), ContainerAction::Restart).await {
        Ok(said) => (true, "Deployed.".to_string(), said),
        Err((unit, why)) if put_back => {
            ways.progress.step(Step::PuttingBack);
            let _ = undo_stack(folder, place, &previous, None, &hash);
            let _ = reload(sd, ways.limit).await;
            let restored = current(ways.settings, place);
            let mut said =
                format!("{unit} didn't start ({why}), so the last version was put back.");
            match held(ways.names, sd, &files, &restored).await {
                Some(taken) => said = format!("{said} It wasn't started: {taken}"),
                None => {
                    let _ = act_on_units(sd, &top_units(&restored), ContainerAction::Restart).await;
                }
            }
            (false, said, Vec::new())
        }
        Err((unit, why)) => (
            false,
            format!("{unit} didn't start: {why}. Undo puts the last version back."),
            Vec::new(),
        ),
    }
}

fn checked(
    kind: StackKind,
    files: &[StackFile],
    limits: &Limits,
) -> Result<Vec<StackFile>, Refusal> {
    match kind {
        StackKind::Quadlet => check_quadlet_files(files, limits),
        StackKind::Compose => check_compose_files(files, limits),
    }
}

/// Whether the kept earlier version of a stack passes the checks:
/// `Err(words)` when it doesn't (or can't be read). None kept passes: Undo
/// itself says there is nothing to put back.
fn earlier_passes(
    settings: &Settings,
    limits: &Limits,
    place: &StackPlace,
) -> Result<Vec<StackFile>, String> {
    let previous = previous_dir(&settings.data, place);
    let earlier = ghostship_engine::stacks_write::read_previous(&previous, place.kind)?;
    let Some(earlier) = earlier else {
        return Ok(Vec::new());
    };
    let files: Vec<StackFile> = earlier
        .into_iter()
        .map(|(name, bytes)| StackFile {
            name,
            text: String::from_utf8_lossy(&bytes).into_owned(),
        })
        .collect();
    match checked(place.kind, &files, limits) {
        Ok(_) => Ok(files),
        Err(refusal) => Err(format!(
            "The earlier version no longer passes Ghostship's checks, so nothing was undone: {}",
            refusal.words()
        )),
    }
}

/// The files a request would start, when it deploys a quadlet stack and they
/// pass what can be checked without the stack lock. For downloading ahead
/// only: the change itself checks everything again under the lock.
fn to_be_started(
    settings: &Settings,
    allowed: &[String],
    key: &[u8],
    request: &ghostship_proto::ToGhostship,
) -> Option<Vec<StackFile>> {
    use ghostship_proto::ToGhostship;
    if !allowed.iter().any(|word| word == "stack_write") {
        return None;
    }
    let place = match request {
        ToGhostship::StackWrite(asked) if asked.deploy => &asked.place,
        ToGhostship::StackAct(asked) if asked.action.may_download() => &asked.place,
        _ => return None,
    };
    if place.kind != StackKind::Quadlet {
        return None;
    }
    let folder = own_folder(settings, place).ok()?;
    let now = current(settings, place);
    // A drop-in can change what a unit starts, and isn't read here.
    if is_protected(&now) || has_drop_ins(&folder) || has_drop_ins(&folder.join(&place.name)) {
        return None;
    }
    let limits = Limits::new(allowed, &settings.stack_bind_roots).for_stack(&place.name);
    match request {
        ToGhostship::StackWrite(asked) => {
            let whole = final_set(&now, &asked.files, &asked.remove);
            checked(place.kind, &whole, &limits).ok()?;
            Some(whole)
        }
        ToGhostship::StackAct(asked) if asked.action == StackAction::Undo => {
            same_as_seen(&as_files(&now), &asked.expect, &hash_with(key)).ok()?;
            earlier_passes(settings, &limits, place).ok()
        }
        _ => {
            ready_to_run(settings, &limits, &folder, place).ok()?;
            Some(now)
        }
    }
}

/// Whether the folder holds a `….d` folder of drop-ins.
fn has_drop_ins(folder: &std::path::Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry.file_name().to_string_lossy().ends_with(".d")
                && entry.file_type().is_ok_and(|kind| !kind.is_file())
        })
    })
}

/// Podman would download inside systemd, saying nothing, with systemd's
/// limit on the start running: what the host lacks is fetched first, before
/// the stack lock is taken, so that nothing waits on a long download.
async fn fetch_ahead(
    docker: Option<&bollard::Docker>,
    files: Option<Vec<StackFile>>,
    progress: &Tracker,
) {
    let (Some(docker), Some(files)) = (docker, files) else {
        return;
    };
    let wanted = fetched_at_start(&files);
    if wanted.is_empty() || !ghostship_engine::update::is_podman(docker).await {
        return;
    }
    let lacking = ghostship_engine::stacks_deploy::lacking(docker, &wanted).await;
    if lacking.is_empty() {
        return;
    }
    progress.plan(&[Step::Downloading, Step::Starting]);
    progress.step(Step::Downloading);
    ghostship_engine::stacks_deploy::fetch(docker, &lacking, progress).await;
    // The download is behind us: a refusal from here on isn't its failure.
    progress.step(Step::Starting);
}

/// Before anything runs a stack's files: they are checked again as they
/// are on disk now (a container may have changed them), and no folder they
/// mount is reached through a symbolic link.
fn ready_to_run(
    settings: &Settings,
    limits: &Limits,
    folder: &std::path::Path,
    place: &StackPlace,
) -> Result<(), String> {
    let files = current(settings, place);
    // A `.env` alone, as Undo of a new stack would leave, is no stack.
    if files.iter().all(|file| file.name == ".env") {
        return Err("that stack isn't on this machine any more".to_string());
    }
    if let Err(refusal) = checked(place.kind, &files, limits) {
        return Err(format!(
            "The stack's files on the machine don't pass Ghostship's checks (they were changed, or the checks are stricter now), so nothing was run: {}",
            refusal.words()
        ));
    }
    let stack = folder.join(&place.name);
    // The env files are read when the stack starts: walked as well.
    let env_files = files
        .iter()
        .filter(|file| place.kind == StackKind::Compose && file.name == "compose.yaml")
        .flat_map(|file| ghostship_proto::stacks::check::compose_env_files(&file.text));
    for source in bind_sources(place.kind, &files)
        .into_iter()
        .chain(env_files)
    {
        if let Some(why) = link_on_the_way(&stack, &source, limits) {
            return Err(format!("Nothing was run: {why}"));
        }
    }
    Ok(())
}

/// Why a mounted folder can't be trusted, when it can't: a symbolic link
/// on the way, a bind root Ghostship can't see (so can't walk), or a part
/// it can't read. Walked from the stack's folder (relative), or from the
/// bind root it is in. A part that doesn't exist yet ends the walk.
fn link_on_the_way(stack: &std::path::Path, source: &str, limits: &Limits) -> Option<String> {
    if limits.powers {
        return None;
    }
    let Some(plain) = normalise(source) else {
        return Some(format!("{source} isn't a plain path."));
    };
    let (start, rest) = if plain.starts_with('/') {
        let Some(root) = limits
            .bind_roots
            .iter()
            .find(|root| plain == **root || plain.starts_with(&format!("{root}/")))
        else {
            return Some(format!("{source} isn't inside a bind root."));
        };
        let root_path = std::path::Path::new(root);
        match std::fs::symlink_metadata(root_path) {
            Ok(found) if found.is_dir() => {}
            _ => {
                return Some(format!(
                    "Ghostship can't see the bind root {root}, so it can't check {source}. Mount each bind root into Ghostship's container at the same path, read-only (see the guide)."
                ));
            }
        }
        (
            root_path.to_path_buf(),
            plain[root.len()..].trim_start_matches('/').to_string(),
        )
    } else {
        (stack.to_path_buf(), plain)
    };
    let mut at = start;
    for part in rest
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
    {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(found) if found.file_type().is_symlink() => {
                return Some(format!(
                    "{source} goes through a symbolic link; folders are mounted only as real folders."
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(_) => {
                return Some(format!("Ghostship couldn't check {source} on the way."));
            }
        }
    }
    None
}

/// The same walk for the folders of the machine a new container or a new
/// volume mounts (2026-12-24): the engine follows a link inside a bind
/// root wherever it leads, so each folder is walked from its bind root
/// first. Named volumes (no path) are skipped; with `stack_powers` any
/// folder may be mounted anyway.
pub fn folder_link<'a>(
    sources: impl Iterator<Item = &'a str>,
    allowed: &[String],
    bind_roots: &[String],
) -> Option<String> {
    folder_link_within(sources, &Limits::new(allowed, bind_roots))
}

fn folder_link_within<'a>(
    sources: impl Iterator<Item = &'a str>,
    limits: &Limits,
) -> Option<String> {
    sources
        .filter(|source| source.starts_with('/'))
        .find_map(|source| link_on_the_way(std::path::Path::new("/"), source, limits))
}

/// The stack as it will be on disk: what is there, without the files
/// removed or written over, with the files written.
pub fn final_set(now: &[StackFile], writing: &[StackFile], remove: &[String]) -> Vec<StackFile> {
    now.iter()
        .filter(|file| {
            !remove.contains(&file.name) && !writing.iter().any(|new| new.name == file.name)
        })
        .cloned()
        .chain(writing.iter().cloned())
        .collect()
}

/// The files whose units are new or change name (a new file, or a changed
/// `ServiceName=`): each is checked against what systemd already has.
fn changing_units(now: &[StackFile], writing: &[StackFile]) -> Vec<StackFile> {
    let units = |file: &StackFile| {
        unit_names(
            file_kind(&file.name).unwrap_or(""),
            stem(&file.name),
            &file.text,
        )
    };
    writing
        .iter()
        .filter(|file| {
            now.iter()
                .find(|kept| kept.name == file.name)
                .is_none_or(|kept| units(kept) != units(file))
        })
        .cloned()
        .collect()
}

/// Writes a stack, and deploys it when asked.
pub async fn write<S: Systemd, N: Holders>(
    mut ways: Ways<'_, S, N>,
    asked: StackWriteRequest,
) -> StackDone {
    let id = asked.id;
    if !ways.allowed.iter().any(|word| word == "stack_write") {
        return done(id, false, NO_STACK_WRITE);
    }
    let folder = match own_folder(ways.settings, &asked.place) {
        Ok(folder) => folder,
        Err(why) => return done(id, false, why),
    };
    let now = current(ways.settings, &asked.place);
    if is_protected(&now) {
        return done(id, false, Refusal::Protected.words());
    }
    if now.is_empty() {
        if let Some(other) = overlapping_stack(ways.settings, &asked.place) {
            return done(
                id,
                false,
                format!(
                    "\"{}\" is too close to the stack \"{other}\" on this machine (names that are the same or one plus -… or _… could take each other's volumes and containers); pick another name",
                    asked.place.name
                ),
            );
        }
        if let Some(docker) = ways.docker {
            let containers = crate::stacks::placed(docker).await;
            if let Some(project) = crate::stacks::project_clash(&containers, &asked.place.name, "")
            {
                return done(
                    id,
                    false,
                    format!(
                        "a compose project named \"{project}\" already runs on this machine, so a new stack can't take that name; pick another"
                    ),
                );
            }
        }
    }
    // The whole stack as it will be is checked, not only the files sent.
    let whole = final_set(&now, &asked.files, &asked.remove);
    let files: Vec<StackFile> = match checked(asked.place.kind, &whole, &ways.limits(&asked.place))
    {
        Ok(checked) => checked
            .into_iter()
            .filter(|file| asked.files.iter().any(|sent| sent.name == file.name))
            .collect(),
        Err(refusal) => return done(id, false, refusal.words()),
    };
    if asked.place.kind == StackKind::Quadlet {
        let new: Vec<StackFile> = files
            .iter()
            .filter(|file| !now.iter().any(|kept| kept.name == file.name))
            .cloned()
            .collect();
        if let Some(refusal) = clashes(&new, &other_quadlets(ways.settings, &asked.place)) {
            return done(id, false, refusal.words());
        }
        let after = final_set(&now, &files, &asked.remove);
        let written = (!asked.deploy).then_some(files.as_slice());
        if let Some(why) = names_refused(&ways, &asked.place, &now, &after, written).await {
            return done(id, false, format!("Nothing was written: {why}"));
        }
        // Without a start nothing asks systemd what a specifier becomes.
        if !asked.deploy
            && let Some(unknown) = named(&after)
                .into_iter()
                .find(|name| !name.known() && files.iter().any(|sent| sent.name == name.file))
        {
            return done(
                id,
                false,
                format!(
                    "Nothing was written: {}: Ghostship can't tell which {} name \"{}\" will be, so can't check it is free. Write the name out.",
                    unknown.file,
                    kind_word(unknown.pod),
                    unknown.name
                ),
            );
        }
        let Some(sd) = ways.sd else {
            return done(id, false, "systemd can't be reached on this machine");
        };
        let settings = ways.settings;
        let place = asked.place.clone();
        let ours = move |source: &str| stack_source(settings, &place, source);
        let changing = changing_units(&now, &files);
        if let Some((file, unit)) = systemd_clash(sd, &changing, &ours).await {
            return done(
                id,
                false,
                Refusal::Clash(file, format!("systemd already has {unit}")).words(),
            );
        }
        // Units of removed files stop before their files go: only this
        // stack's own.
        let stopping = units_of_removed(&now, &asked.remove);
        if let Some(unit) = foreign_unit(sd, &stopping, &ours).await {
            return done(
                id,
                false,
                format!("{unit} is made by a file outside this stack, so nothing was written."),
            );
        }
        if let Err((unit, why)) = act_on_units(sd, &stopping, ContainerAction::Stop).await {
            return done(
                id,
                false,
                format!("{unit} couldn't be stopped ({why}), so nothing was written."),
            );
        }
        // A container that exits non-zero on stop leaves its unit failed:
        // cleared, so the removed file's unit isn't left listed.
        for unit in &stopping {
            sd.reset_failed(unit).await;
        }
    }
    let previous = previous_dir(&ways.settings.data, &asked.place);
    let writing: Vec<(String, Vec<u8>)> = files
        .iter()
        .map(|file| (file.name.clone(), file.text.clone().into_bytes()))
        .collect();
    let hash = hash_with(ways.key);
    let (marks, kept) = match write_stack(
        &folder,
        &asked.place,
        &previous,
        &writing,
        &asked.remove,
        &asked.expect,
        &hash,
    ) {
        Ok(written) => (written.marks, written.kept),
        Err(why) => return done(id, false, why),
    };
    let watched: Vec<WatchedFile> = marks
        .into_iter()
        .map(|(name, hmac)| WatchedFile {
            path: watched_path(&asked.place, &name),
            hmac,
        })
        .collect();
    let mut answer = done(id, true, if kept { "Saved." } else { NOT_KEPT });
    answer.watched = watched;
    if asked.deploy {
        if asked.place.kind == StackKind::Compose {
            if let Err(why) = ready_to_run(
                ways.settings,
                &ways.limits(&asked.place),
                &folder,
                &asked.place,
            ) {
                answer.ok = false;
                answer.message = why;
                return answer;
            }
            let (ok, message, output) = compose_run(
                ways.docker,
                ways.settings,
                &folder,
                &asked.place,
                ghostship_engine::compose::ComposeVerb::Up,
                &ways.progress,
            )
            .await;
            answer.ok = ok;
            answer.message = match (ok, kept) {
                (true, true) => "Written and deployed.".to_string(),
                (true, false) => format!("Deployed. {NOT_KEPT}"),
                (false, _) => message,
            };
            answer.output = output;
            return answer;
        }
        let (ok, message, output) = deploy_now(
            &mut ways,
            &folder,
            &asked.place,
            asked.put_back_on_failure,
            &now,
        )
        .await;
        answer.ok = ok;
        answer.message = if ok && !kept {
            format!("{message} {NOT_KEPT}")
        } else {
            message
        };
        answer.output = output;
    }
    answer
}

/// Acts on a whole stack.
pub async fn act<S: Systemd, N: Holders>(
    mut ways: Ways<'_, S, N>,
    asked: StackActRequest,
) -> StackDone {
    let id = asked.id;
    if !ways.allowed.iter().any(|word| word == "stack_write") {
        return done(id, false, NO_STACK_WRITE);
    }
    let folder = match own_folder(ways.settings, &asked.place) {
        Ok(folder) => folder,
        Err(why) => return done(id, false, why),
    };
    let now = current(ways.settings, &asked.place);
    if is_protected(&now) {
        return done(id, false, Refusal::Protected.words());
    }
    let hash = hash_with(ways.key);
    // Undo and Remove change files: only if the stack is as last seen.
    if matches!(asked.action, StackAction::Undo | StackAction::Remove)
        && let Err(why) = same_as_seen(&as_files(&now), &asked.expect, &hash)
    {
        return done(id, false, why);
    }
    // Undo puts back only an earlier version that passes the checks as they
    // are now (it may have been kept before they got stricter).
    if asked.action == StackAction::Undo {
        let earlier = match earlier_passes(ways.settings, &ways.limits(&asked.place), &asked.place)
        {
            Ok(earlier) => earlier,
            Err(why) => return done(id, false, why),
        };
        // Its names too, before anything is stopped or swapped.
        if asked.place.kind == StackKind::Quadlet
            && let Some(why) = names_refused(&ways, &asked.place, &now, &earlier, None).await
        {
            return done(id, false, format!("Nothing was undone: {why}"));
        }
    }
    if asked.place.kind == StackKind::Compose {
        return compose_act(&ways, &folder, asked).await;
    }
    // Only a stack that is there: an action on none says so, not "Done".
    let there =
        std::fs::symlink_metadata(folder.join(&asked.place.name)).is_ok_and(|found| found.is_dir());
    if !there && asked.action != StackAction::Undo {
        return done(id, false, "that stack isn't on this machine any more");
    }
    if matches!(asked.action, StackAction::Start | StackAction::Restart)
        && let Err(why) = ready_to_run(
            ways.settings,
            &ways.limits(&asked.place),
            &folder,
            &asked.place,
        )
    {
        return done(id, false, why);
    }
    let Some(sd) = ways.sd else {
        return done(id, false, "systemd can't be reached on this machine");
    };
    let previous = previous_dir(&ways.settings.data, &asked.place);
    let units = top_units(&now);
    // The volumes and networks first, then the containers that use them:
    // stopping goes in reverse, so the containers stop first.
    let all_units: Vec<String> = ghostship_engine::stacks_deploy::support_units(&now)
        .into_iter()
        .chain(units.iter().cloned())
        .collect();
    if !matches!(asked.action, StackAction::Undo | StackAction::Deploy) {
        let ours = |source: &str| stack_source(ways.settings, &asked.place, source);
        if let Some(unit) = foreign_unit(sd, &units, &ours).await {
            return done(
                id,
                false,
                format!("{unit} is made by a file outside this stack, so nothing was done."),
            );
        }
    }
    // Before the stop of a Restart too: what it stops must be able to start.
    if matches!(asked.action, StackAction::Start | StackAction::Restart) {
        let why = match shared_name(ways.settings, &asked.place, &named(&now), &named(&now)) {
            Some(why) => Some(why),
            None => held(ways.names, sd, &now, &now).await,
        };
        if let Some(why) = why {
            return done(id, false, format!("Nothing was started: {why}"));
        }
    }
    let (ok, message, output) = match asked.action {
        StackAction::Deploy => deploy_now(&mut ways, &folder, &asked.place, false, &now).await,
        StackAction::Start | StackAction::Stop | StackAction::Restart => {
            let action = match asked.action {
                StackAction::Start => ContainerAction::Start,
                StackAction::Stop => ContainerAction::Stop,
                _ => ContainerAction::Restart,
            };
            match act_on_units(sd, &units, action).await {
                Ok(said) => (true, "Done.".to_string(), said),
                Err((unit, why)) => (false, format!("{unit}: {why}"), Vec::new()),
            }
        }
        StackAction::Undo => {
            // Units of files the earlier version doesn't have stop first, as
            // in a write: otherwise they run on with no file (`not-found`).
            let earlier =
                ghostship_engine::stacks_write::read_previous(&previous, asked.place.kind)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
            let going: Vec<String> = now
                .iter()
                .filter(|file| !earlier.contains_key(&file.name))
                .map(|file| file.name.clone())
                .collect();
            let stopping = units_of_removed(&now, &going);
            let ours = |source: &str| stack_source(ways.settings, &asked.place, source);
            if let Some(unit) = foreign_unit(sd, &stopping, &ours).await {
                return done(
                    id,
                    false,
                    format!("{unit} is made by a file outside this stack, so nothing was undone."),
                );
            }
            if let Err((unit, why)) = act_on_units(sd, &stopping, ContainerAction::Stop).await {
                return done(
                    id,
                    false,
                    format!("{unit} couldn't be stopped ({why}), so nothing was undone."),
                );
            }
            for unit in &stopping {
                sd.reset_failed(unit).await;
            }
            match undo_stack(&folder, &asked.place, &previous, Some(&asked.expect), &hash) {
                Ok(undone) => {
                    let (ok, message, output) =
                        deploy_now(&mut ways, &folder, &asked.place, false, &now).await;
                    if undone.kept {
                        (ok, message, output)
                    } else {
                        (ok, format!("{message} {NOT_KEPT}"), output)
                    }
                }
                Err(why) => (false, why, Vec::new()),
            }
        }
        StackAction::Remove => match act_on_units(sd, &all_units, ContainerAction::Stop).await {
            Err((unit, why)) => (
                false,
                format!("{unit} couldn't be stopped ({why}), so nothing was removed."),
                Vec::new(),
            ),
            Ok(mut said) => {
                // Cleared while the file is still there: root Podman's polkit
                // rule only lets Ghostship clear a unit whose file is a quadlet,
                // so after the removal it is refused, and the stopped unit stayed
                // listed as failed (live check, 2026-12-15).
                for unit in &all_units {
                    sd.reset_failed(unit).await;
                }
                match remove_stack_files(&folder, &asked.place, &previous, &asked.expect, &hash) {
                    Err(why) => (false, why, said),
                    Ok(()) => match reload(sd, ways.limit).await {
                        Ok(()) => {
                            // Only this stack's own units (checked above).
                            for unit in &all_units {
                                sd.reset_failed(unit).await;
                            }
                            said.truncate(MAX_OUTPUT_LINES);
                            (true, "Removed. Undo brings it back.".to_string(), said)
                        }
                        Err(why) => (false, format!("Removed, but {why}"), said),
                    },
                }
            }
        },
    };
    let mut answer = done(id, ok, message);
    answer.output = output;
    answer
}

/// An action on a compose stack, through the helper. Remove brings the
/// project down (never its volumes), then keeps the files as the previous
/// version and removes them; Undo puts the previous version back and
/// brings it up.
async fn compose_act<S: Systemd, N: Holders>(
    ways: &Ways<'_, S, N>,
    folder: &std::path::Path,
    asked: StackActRequest,
) -> StackDone {
    use ghostship_engine::compose::ComposeVerb;
    let previous = previous_dir(&ways.settings.data, &asked.place);
    // Only a stack that is there: docker would make a missing folder itself,
    // owned by root.
    let there =
        std::fs::symlink_metadata(folder.join(&asked.place.name)).is_ok_and(|found| found.is_dir());
    if !there && asked.action != StackAction::Undo {
        return done(asked.id, false, "that stack isn't on this machine any more");
    }
    let hash = hash_with(ways.key);
    let limits = ways.limits(&asked.place);
    let ready = || ready_to_run(ways.settings, &limits, folder, &asked.place);
    let run = |verb| {
        compose_run(
            ways.docker,
            ways.settings,
            folder,
            &asked.place,
            verb,
            &ways.progress,
        )
    };
    let (ok, message, output) = match asked.action {
        StackAction::Deploy | StackAction::Start | StackAction::Restart => match ready() {
            Err(why) => (false, why, Vec::new()),
            Ok(()) if asked.action == StackAction::Restart => run(ComposeVerb::Restart).await,
            Ok(()) => run(ComposeVerb::Up).await,
        },
        StackAction::Stop => run(ComposeVerb::Stop).await,
        StackAction::Undo => {
            match undo_stack(folder, &asked.place, &previous, Some(&asked.expect), &hash) {
                Ok(_) if ready().is_err() => {
                    // Swapped back: the files stay as they were before Undo.
                    let why = ready().err().unwrap_or_default();
                    let _ = undo_stack(folder, &asked.place, &previous, None, &hash);
                    (false, format!("Nothing was undone: {why}"), Vec::new())
                }
                Ok(undone) => {
                    let (ok, message, output) = run(ComposeVerb::Up).await;
                    if undone.kept {
                        (ok, message, output)
                    } else {
                        (ok, format!("{message} {NOT_KEPT}"), output)
                    }
                }
                Err(why) => (false, why, Vec::new()),
            }
        }
        StackAction::Remove => {
            let (ok, why, output) = run(ComposeVerb::Down).await;
            // A Down leaves the containers of a service the file no longer
            // names, and one for only the profiles that are on leaves the
            // others': the files stay while any is there.
            let left = match ways.docker {
                Some(docker) if ok => crate::stacks::project_gone(docker, &asked.place.name).await,
                _ => Ok(()),
            };
            if !ok {
                (
                    false,
                    format!("The stack couldn't be stopped ({why}), so nothing was removed."),
                    output,
                )
            } else if let Err(why) = left {
                (false, why, output)
            } else {
                match remove_stack_files(folder, &asked.place, &previous, &asked.expect, &hash) {
                    Ok(()) => (true, "Removed. Undo brings it back.".to_string(), output),
                    Err(why) => (false, why, output),
                }
            }
        }
    };
    let mut answer = done(asked.id, ok, message);
    answer.output = output;
    answer
}

/// Writing a stack, or any action but Stop, needs `stack_write` and
/// `stack_powers` (0.0.4): `Some(words)` when refused.
pub fn gate(allowed: &[String], request: &ghostship_proto::ToGhostship) -> Option<&'static str> {
    use ghostship_proto::stacks::powers::{WRITE_NEEDS_POWERS, writes_stacks};
    let changes = match request {
        ghostship_proto::ToGhostship::StackWrite(_) => true,
        ghostship_proto::ToGhostship::StackAct(asked) => asked.action != StackAction::Stop,
        _ => false,
    };
    (changes && !writes_stacks(allowed)).then_some(WRITE_NEEDS_POWERS)
}

/// The longest a stack request may take.
pub const STACK_SECONDS: u64 = 5 * 60;

// Why a stack request is refused, where Ghostship's own log says the reason
// too (`host_log`): only words that hold nothing of the request or the host.
pub const NO_STACK_WRITE: &str = "this machine doesn't allow \"stack_write\"";
pub const BUSY: &str = "this machine is busy; try again in a moment";
pub const TOOK_TOO_LONG: &str = "the stack change took too long; check the machine";

/// A write or an action from Bottleship, answered: systemd reached when
/// the host named it, the inventory's key for the hashes, and the stack as
/// it is afterwards in the answer.
pub async fn handle(
    settings: &Settings,
    allowed: &[String],
    rootless: bool,
    reloads: &tokio::sync::Mutex<ReloadLimit>,
    docker: Option<&bollard::Docker>,
    request: ghostship_proto::ToGhostship,
    progress: &Tracker,
) -> StackDone {
    let id = request.id().unwrap_or(0);
    let key = match crate::inventory::hash_key(&settings.data) {
        Ok(key) => key,
        Err(why) => return done(id, false, why),
    };
    let bus = match settings.systemd.as_deref() {
        Some(address) => crate::systemd::connect(address).await.ok(),
        None => None,
    };
    if let Some(why) = gate(allowed, &request) {
        return done(id, false, why);
    }
    fetch_ahead(
        docker,
        to_be_started(settings, allowed, &key, &request),
        progress,
    )
    .await;
    let names = Podman {
        socket: &settings.socket,
    };
    let mut limit = reloads.lock().await;
    let (mut answer, place) = match request {
        ghostship_proto::ToGhostship::StackWrite(asked) => {
            let place = asked.place.clone();
            let ways = Ways {
                settings,
                allowed,
                sd: bus.as_ref(),
                limit: &mut limit,
                rootless,
                key: &key,
                docker,
                names: &names,
                progress: progress.clone(),
            };
            (write(ways, asked).await, place)
        }
        ghostship_proto::ToGhostship::StackAct(asked) => {
            let place = asked.place.clone();
            let ways = Ways {
                settings,
                allowed,
                sd: bus.as_ref(),
                limit: &mut limit,
                rootless,
                key: &key,
                docker,
                names: &names,
                progress: progress.clone(),
            };
            (act(ways, asked).await, place)
        }
        _ => return done(id, false, "not a stack change"),
    };
    drop(limit);
    let (_, _, stacks, _) = crate::stacks::summaries(settings, allowed, docker).await;
    answer.summary = stacks.into_iter().find(|stack| stack.place == place);
    answer
}

#[cfg(test)]
#[path = "stack_change_tests.rs"]
mod tests;
