//! The words of a stack's page, the editor and the review (spec section 9).
//! Kept here, beside the machine pages' words, as most carry a file's or a
//! stack's name, which `Text` (fixed text only) can't.

pub const LOG_SUBJECT: &str = "Stacks";

pub const FILES: &str = "Files";
pub const SERVICES: &str = "Services";
pub const WARNINGS: &str = "Warnings";
pub const DEPLOY: &str = "Deploy";
pub const START: &str = "Start";
pub const STOP: &str = "Stop";
pub const RESTART: &str = "Restart";
pub const EDIT: &str = "Edit";
pub const UNDO: &str = "Undo last change";
pub const UNDO_REMOVED: &str =
    "If you removed it from Bottleship, Undo last change puts its files back and starts it again.";
pub const REMOVE: &str = "Remove";
pub const REMOVE_CONFIRM: &str = "Remove this stack? Its services stop and its files are kept as the last version, so Undo brings it back. Volumes and their data stay.";
pub const REMOVE_YES: &str = "Yes, remove it";
pub const CANCEL: &str = "Cancel";
pub const PROTECTED: &str = "Protected: Bottleship doesn't change Ghostship, Bottleship or Caddy, or anything labelled ghostship.protected=true.";
pub const VIEW_ONLY: &str = "Written outside Bottleship's folder: view only. To edit it here, move its files into Bottleship's stacks folder on the host (see the guide).";
/// A project Ghostship knows only by its containers.
pub const CONTAINERS_ONLY: &str = "Found by its running containers only: its file is not in a folder the host names, so there is nothing here to show or change. To manage it here, add its folder to the host's stack folders (see the guide).";
pub const TEXT_HIDDEN: &str = "File contents are shown only where the host allows stack_read.";
pub const WRITE_OFF: &str = "Writing stacks is off on this host. It needs both stack_write and stack_powers in GHOSTSHIP_ALLOW on the host, because writing stacks gives Bottleship's admins root on it (see the guide).";
pub const WRITE_IS_ROOT: &str = "Writing stacks gives Bottleship's admins root on this host. Only turn it on where you'd give them root.";
pub const NAME_LABEL: &str = "Stack name";
pub const NAME_HINT: &str = "Lower-case letters, digits, - and _. At most 40.";
pub const KIND_LABEL: &str = "Kind";
pub const KIND_QUADLET: &str = "Quadlets (Podman under systemd)";
pub const KIND_COMPOSE: &str = "Compose";
pub const FILE_NAME_LABEL: &str = "File name";
pub const FILE_NAME_HINT: &str = "Like jellyfin.container. Kinds: .container, .pod, .network, .volume, .kube, .image, and the .yaml or .env files they use.";
pub const ADD_FILE: &str = "Add a file";
pub const ADD_FILE_TEXT: &str = "Contents of the new file";
pub const REMOVE_FILE: &str = "Remove this file";
pub const REVIEW: &str = "Review changes";
pub const ADDED: &str = "added";
pub const REMOVED: &str = "removed";
pub const NEW_FILE: &str = "New file";
pub const FILE_GONE: &str = "File removed";
pub const NO_CHANGES: &str = "Nothing changed.";
pub const WRITE_DEPLOY: &str = "Write and deploy";
pub const WRITE_ONLY: &str = "Write only";
pub const DRAFT_GONE: &str =
    "This draft has expired. Drafts last 15 minutes and are never saved. Open the editor again.";
pub const TOO_BIG: &str = "This stack is too big to send in one go: at most 40 KiB of text.";
pub const BAD_NAME: &str = "That stack name can't be used. Lower-case letters, digits, - and _, at most 40, and not a name the host's own services use (systemd, caddy, bottleship, ghostship, podman, docker and the like).";
pub const NOT_FOUND: &str = "This stack isn't in the host's latest list. It may have been removed; the list comes in with the containers every few minutes.";
pub const NEW_STACK: &str = "New stack";
pub const WARN_FIX: &str = "Add :Z";
pub const POWERS_HEADING: &str = "What these files allow";
pub const CHECKS_HEADING: &str = "Ghostship would refuse this";
pub const SOURCE_HAND: &str = "by hand";
pub const SOURCE_TEMPLATE: &str = "from a template";
pub const SOURCE_GIT: &str = "from Git";
pub const SOURCE_CONVERT: &str = "from a compose file";
pub const COL_UNIT: &str = "Service";
pub const COL_FILE: &str = "File";
pub const COL_STATE: &str = "State";
pub const SETTINGS_HEADING: &str = "Stacks";
pub const SETTINGS_TEXT: &str = "Stacks are apps made of a few quadlet or compose files. A host's owner turns reading and writing them on, on the host itself.";
pub const SETTINGS_ALL: &str = "Stacks on every host";
pub const SETTINGS_GUIDE: &str =
    "How to turn them on: the Stacks part of the Ghostship guide (docs/GHOSTSHIP.md).";
pub const OUTPUT: &str = "What the host said";
pub const NO_UNITS: &str = "No services yet: deploy to start them.";
// Only looking: "nothing was done" here reads as if said of the change just asked for.
pub const FILES_NOT_CONNECTED: &str = "The host isn't connected, so its files can't be shown now.";
pub const FILES_NO_ANSWER: &str = "No answer came from the host, so its files can't be shown now.";

pub fn source(how: &str) -> String {
    let how = match how {
        "template" => SOURCE_TEMPLATE,
        "git" => SOURCE_GIT,
        "convert" => SOURCE_CONVERT,
        _ => SOURCE_HAND,
    };
    format!("Made {how}")
}

pub fn file_text(file: &str) -> String {
    format!("Contents of {file}")
}

pub fn review_heading(stack: &str, machine: &str) -> String {
    format!("Changes to {stack} on {machine}")
}

pub fn same_lines(count: usize) -> String {
    format!("{count} lines unchanged")
}

pub fn stack_heading(stack: &str, machine: &str) -> String {
    format!("{stack} on {machine}")
}

pub fn fix_shared(container: &str) -> String {
    format!("Add :z (also used by {container})")
}

pub fn selinux_private_shared(file: &str, source: &str, container: &str) -> String {
    format!(
        "{file}: the folder {source} has :Z, which keeps it to this container, but {container} uses it too. Each start of this one shuts {container} out of it."
    )
}

pub fn fix_private_shared(container: &str) -> String {
    format!("Use :z (shared with {container})")
}

pub fn selinux_no_label(file: &str, source: &str) -> String {
    format!(
        "{file}: the folder {source} has no :Z or :z. This host uses SELinux, so the container may be refused access to it."
    )
}

pub fn selinux_system(file: &str, source: &str) -> String {
    format!(
        "{file}: {source} is a system folder. Relabelling it with :Z or :z can stop the host from working. Mount a folder inside it instead."
    )
}

pub fn name_clash(file: &str, other: &str) -> String {
    format!("{file}: another service already has this name ({other}).")
}

/// One power, in words.
pub fn power(file: &str, power: &super::review::Power) -> String {
    use super::review::Power;
    match power {
        Power::Privileged => {
            format!("{file} runs privileged: the container can do anything on the host.")
        }
        Power::HostNetwork => format!("{file} uses the host's own network."),
        Power::HostPid => format!("{file} can see the host's processes."),
        Power::HostIpc => format!("{file} shares memory with the host's own programs."),
        Power::Socket => {
            format!("{file} mounts the container engine's socket: it can control every container.")
        }
        Power::SystemFolder(source) => format!("{file} mounts {source}, a system folder."),
        Power::Devices(list) => format!("{file} gets devices: {}.", list.join(", ")),
        Power::Caps(list) => format!("{file} adds capabilities: {}.", list.join(", ")),
    }
}

pub fn over_engine_data(file: &str, folder: &str) -> String {
    format!(
        "{file} mounts {folder}, which can hold Ghostship's own data: the host's key and what it allows could be read there."
    )
}

/// For the activity log.
pub fn log_read(stack: &str) -> String {
    format!("read files of {stack}")
}

/// "write media: web.container, db.container (Written.)"
pub fn log_write(action: &str, stack: &str, files: &[String], outcome: &str) -> String {
    format!("{action} {stack}: {} ({outcome})", files.join(", "))
}

pub fn log_action(action: &str, stack: &str, outcome: &str) -> String {
    format!("{action} {stack}: {outcome}")
}

// ------------------------------------------------------------ convert

pub const CONVERT_BUTTON: &str = "Convert to quadlets";

// C5 Task 13: copy a stack to another machine.
pub const COPY_BUTTON: &str = "Copy to another host";
pub const COPY_ABOUT: &str = "The files are read from this host and shown on the other host's review page, checked against what that host allows. Nothing is written until you write it there.";
pub const COPY_TARGET: &str = "Copy to";
pub const COPY_NONE: &str =
    "No other host writes stacks (it needs stack_write and stack_powers in GHOSTSHIP_ALLOW).";
pub const COPY_ENV: &str = "Bring the .env files too";
pub const COPY_ENV_HINT: &str = "Only when both hosts allow showing hidden values (the word console). Otherwise the .env files stay here, values Bottleship recognises as secrets are left empty in the copy for you to fill in on the review page, and a Kubernetes Secret file stops the copy.";
/// Shown as a warning on the copy page.
pub const COPY_CHECK_FILES: &str = "A secret Bottleship can't recognise, such as one inside a command or under a plain name, is copied as it is. Check the files on the review page.";
pub const COPY_REVIEW: &str = "Review on that host";
pub const COPY_NEEDS_READ: &str = "Copying needs stack_read on this host, to read the files.";
pub const COPY_SAME_MACHINE: &str = "Pick another host: this one has the stack already.";
pub const COPY_COMPOSE_NEEDS_DOCKER: &str =
    "A compose stack goes to a host running Docker. For Podman, convert it to quadlets first.";
pub const COPY_QUADLET_NEEDS_PODMAN: &str = "A quadlet stack goes to a host running Podman.";
pub const COPY_NOTHING: &str = "There was nothing to copy but .env files.";

pub fn copy_heading(stack: &str) -> String {
    format!("Copy {stack} to another host")
}
pub const CONVERT_NOTES: &str = "Notes";
pub const CONVERT_AUTO_UPDATE: &str =
    "Let Bottleship update these containers (AutoUpdate=registry)";
pub const CONVERT_STOP_OLD: &str = "Stop the compose containers first (they are kept, not removed)";
pub const CONVERT_EDIT: &str = "Edit before writing";
pub const CONVERT_WRITE: &str = "Write as a new quadlet stack";
pub const CONVERT_FULL_IMAGE: &str = "Short image names were given their full name.";
pub const CONVERT_NO_BUILD: &str = "build: Bottleship never builds images. Use a published image.";
pub const CONVERT_ONLY_PODMAN: &str = "Converting to quadlets is for hosts running Podman.";
pub const CONVERT_NO_COMPOSE_FILE: &str = "This stack has no compose file to convert.";

pub fn convert_heading(project: &str) -> String {
    format!("{project} as quadlets")
}

pub fn convert_header(project: &str) -> String {
    format!("# Made by Bottleship from {project}'s compose file. Check it before deploying.")
}

pub fn convert_refused(list: &str) -> String {
    format!(
        "These can't be converted: {list}. Change them in the compose file, or write the quadlets by hand."
    )
}

pub fn convert_relative(source: &str, project: &str) -> String {
    let rest = source.trim_start_matches("./").trim_start_matches("~/");
    format!(
        "{source} would keep the app's data inside the quadlet folder. Use the full host path, like /srv/{project}/{rest}."
    )
}

pub fn convert_no_healthcheck(name: &str) -> String {
    format!("{name} has no health check, so 'wait until healthy' can't be kept.")
}

pub fn convert_env_file_name(name: &str) -> String {
    format!("Only the project's .env file can be carried over. Give {name}'s full host path.")
}

pub fn convert_unset(name: &str) -> String {
    format!("{name} isn't set in the project's .env and has no default.")
}

/// "web: build", or the build words for `build`.
pub fn convert_refused_key(service: &str, key: &str) -> String {
    if key == "build" {
        return format!("{service}: {CONVERT_NO_BUILD}");
    }
    format!("{service}: {key}")
}

pub fn convert_unknown(service: &str, key: &str) -> String {
    format!("{service}: {key} (not known to Bottleship's conversion)")
}

pub fn convert_ignored(service: &str, key: &str) -> String {
    format!("{service}: {key} is left out (it doesn't apply to quadlets).")
}

// App templates (C4, plan Task 13).
pub const TEMPLATES: &str = "App templates";
pub const ADD_APP: &str = "Add an app";
pub const TEMPLATES_INTRO: &str = "Pick an app, fill in a few fields, and its stack goes to the same review as one you write by hand. Nothing is sent before you check it there.";
pub const TEMPLATE_SEARCH: &str = "Search";
pub const TEMPLATE_CATEGORY: &str = "Category";
pub const TEMPLATE_ANY_CATEGORY: &str = "Any";
pub const TEMPLATE_FIND: &str = "Find";
pub const TEMPLATES_NONE: &str = "No templates match.";
pub const TEMPLATE_NOT_HERE: &str = "Not for this host's engine.";
pub const TEMPLATE_GONE: &str = "There is no such template.";
pub const TEMPLATE_PASSWORD_HINT: &str = "Leave empty and Bottleship makes a strong one; you see it on the review page. At least 8 characters, no spaces.";
pub const TEMPLATE_MADE_PASSWORDS: &str = "Bottleship made the passwords this app needs. They are in the files below: copy them somewhere safe now, as Bottleship doesn't keep them.";
pub const BACK_TO_MACHINE: &str = "Back to the host";
pub const TEMPLATE_PICK_MACHINE: &str = "Add an app to";
pub const TEMPLATE_NO_MACHINE: &str = "No host lets Bottleship write stacks yet. A host's owner turns it on with stack_write in GHOSTSHIP_ALLOW (see the guide).";
pub const SETTINGS_TEMPLATES: &str = "Add an app from a template";

pub fn template_use(app: &str) -> String {
    format!("Add {app}")
}

/// On a stack made from a template: add the app to Bottleship's apps.
pub fn template_add_app(app: &str) -> String {
    format!("Add {app} to Bottleship's apps")
}

pub fn template_failed(labels: &str) -> String {
    format!("Check these and try again: {labels}.")
}

pub fn template_name_taken(stack: &str) -> String {
    format!("A stack called {stack} is already on this host")
}

/// Which folders a template may use on this machine. Templates are only
/// offered where writing stacks is allowed, which needs stack_powers for
/// now: any folder, unless the owner named bind roots.
pub fn template_folder_hint(limits: &ghostship_proto::stacks::powers::Limits) -> String {
    if limits.powers {
        "A folder on the host, as its full path (like /srv/media).".to_string()
    } else if limits.bind_roots.is_empty() {
        "This host doesn't let stacks use its folders yet. Add one with GHOSTSHIP_STACK_BIND_ROOTS in Ghostship's settings on the host (like /srv/media), or allow stack powers.".to_string()
    } else {
        format!(
            "A folder on the host, inside {}.",
            limits.bind_roots.join(" or ")
        )
    }
}

// ------------------------------------------------------------ from Git (C4)

pub const GIT_HEADING: &str = "Deploy from Git";
pub const GIT_INTRO: &str = "Bottleship takes only the stack's files from the repository. It never runs anything from it and never builds images.";
pub const GIT_DOT_ENV: &str =
    "A .env in the repository isn't used; the stack's own .env is made and changed in its editor.";
pub const GIT_KIND_LABEL: &str = "Git host";
pub const GIT_KIND_FORGEJO: &str = "Forgejo or Gitea";
pub const GIT_KIND_GITHUB: &str = "GitHub";
pub const GIT_REPO_LABEL: &str = "Repository";
pub const GIT_REPO_HINT: &str = "Its address, like https://git.example.com/sam/stacks.";
pub const GIT_BRANCH_LABEL: &str = "Branch";
pub const GIT_PATH_LABEL: &str = "Folder in the repository";
pub const GIT_PATH_HINT: &str = "Only the files directly in it are taken. Empty for the top.";
pub const GIT_TOKEN_LABEL: &str = "Read token (for a private repository)";
pub const GIT_TOKEN_HINT: &str =
    "Never shown again. Leave empty to keep the one saved for this repository.";
pub const GIT_HOW_LABEL: &str = "Check for changes";
pub const GIT_HOW_HOOK: &str = "When the Git host says (webhook)";
pub const GIT_SAVE: &str = "Save and fetch the first version";
pub const GIT_APPROVE: &str = "Approve and deploy";
pub const GIT_REVIEW: &str = "Review the waiting version";
pub const GIT_CHECK_NOW: &str = "Check now";
pub const GIT_REMOVE: &str = "Stop deploying from Git";
pub const GIT_HELD_POWERS: &str = "it asks for more power than the approved one";
pub const GIT_HELD_FIRST: &str = "the first version needs your approval";
pub const GIT_STOPPED: &str =
    "Automatic deploys stopped: the admin who set this up is no longer an admin. Set it up again.";
pub const GIT_HOOK_ADDRESS: &str = "Webhook address";
pub const GIT_HOOK_SECRET: &str = "Webhook secret (shown once)";
pub const GIT_SECRET_ONCE: &str = "Copy the secret now: Bottleship shows it only this once. Paste both into the repository's webhook settings, with the content type application/json and push events.";
pub const GIT_SAVED_TITLE: &str = "Deploying from Git is set up";
pub const GIT_BAD_REPO: &str =
    "That isn't a repository address Bottleship reads (https://host/owner/name).";
pub const GIT_BAD_BRANCH: &str = "Letters, digits, ., _, - and /.";
pub const GIT_BAD_PATH: &str = "Folder names separated by /, no . or ..";
pub const GIT_BAD_TOKEN: &str = "At most 200 characters, no spaces.";
pub const GIT_BAD_HOW: &str = "Choose how often to check.";
pub const GIT_CHECKING: &str = "Looking for a new version. Its result shows here in a moment.";
pub const GIT_NOT_HERE: &str = "Only stacks in Bottleship's own stacks folder can be deployed from Git, where writing stacks is on.";

pub fn git_how_every(minutes: i64) -> String {
    match minutes {
        60 => "Every hour".to_string(),
        360 => "Every 6 hours".to_string(),
        1440 => "Every day".to_string(),
        _ => format!("Every {minutes} minutes"),
    }
}

pub fn git_first_review(repository: &str) -> String {
    format!("This version is from {repository}. Nothing is deployed until you approve it.")
}

pub fn git_held(reason: &str) -> String {
    format!("A new version waits for you: {reason}.")
}

pub fn git_held_convert(why: &str) -> String {
    format!("it can't be converted ({why})")
}

pub fn git_held_refused(why: &str) -> String {
    format!("Ghostship's checks refuse it ({why})")
}

pub fn git_from(repository: &str, branch: &str, path: &str) -> String {
    if path.is_empty() {
        format!("Deploys from {repository}, branch {branch}.")
    } else {
        format!("Deploys from {repository}, branch {branch}, folder {path}.")
    }
}

pub fn git_last(time: &str, result: &str) -> String {
    format!("Last checked {time}: {result}")
}

/// A check's result, for the stack's page (kept at most 300 characters).
pub const GIT_RESULT_UNCHANGED: &str = "no new version";
pub const GIT_RESULT_DEPLOYED: &str = "deployed the new version";
pub const GIT_RESULT_HELD: &str = "a new version waits for approval";
pub const GIT_RESULT_STOPPED: &str =
    "not deployed: the admin who set this up is no longer an admin";
pub const GIT_RESULT_WRITE_OFF: &str = "not deployed: writing stacks is off on this host";
pub const GIT_RESULT_GONE: &str = "the stack or its host is gone";

pub fn git_result_download(why: &str) -> String {
    format!("couldn't download the branch ({why})")
}

pub fn git_result_files(why: &str) -> String {
    format!("no stack in the branch ({why})")
}

pub fn git_result_failed(said: &str) -> String {
    format!("the deploy failed: {said}")
}

pub fn git_refused(refused: &crate::stacks::git::Refused) -> String {
    use crate::stacks::git::Refused;
    match refused {
        Refused::Zip => "the archive couldn't be read".to_string(),
        Refused::NoFiles => "no stack files directly in the folder".to_string(),
        Refused::TooMany => format!(
            "more than {} stack files",
            ghostship_proto::stacks::MAX_STACK_FILES
        ),
        Refused::TooBig(name) => format!("{name} is too big"),
        Refused::NotText(name) => format!("{name} isn't text"),
    }
}

/// What a hold says, for the page and the stored reason.
pub fn git_hold_reason(held: &crate::stacks::git::Held) -> String {
    use crate::stacks::git::Held;
    match held {
        Held::First => GIT_HELD_FIRST.to_string(),
        Held::Powers => GIT_HELD_POWERS.to_string(),
        Held::Convert(why) => git_held_convert(why),
        Held::Refused(why) => git_held_refused(why),
    }
}

pub const GIT_LOG_SET_UP: &str = "deploy from Git set up for";
pub const GIT_LOG_STOPPED: &str = "stopped deploying";
pub const GIT_LOG_FAILED: &str = "deploy failed for";
pub const LOG_WRITE: &str = "write";
pub const LOG_WRITE_AND_DEPLOY: &str = "write and deploy";

/// "media on Basement box": an alert's subject.
pub fn stack_on(stack: &str, machine: &str) -> String {
    format!("{stack} on {machine}")
}

pub fn log_git(action: &str, stack: &str, repository: &str, outcome: &str) -> String {
    format!("{action} {stack} from {repository}: {outcome}")
}

// ------------------------------------------------------------ scheduled jobs (C4)

pub const JOBS_HEADING: &str = "Scheduled jobs";
pub const JOBS_WHAT: &str =
    "Remove unused images, or update containers, in each host's update window.";
pub const JOBS_OPEN: &str = "Change scheduled jobs";
pub const JOBS_INTRO: &str = "Two kinds only. Both run in each host's update window.";
pub const JOB_PRUNE: &str = "Remove unused images";
pub const JOB_UPDATE: &str = "Update in the window";
pub const JOB_UPDATE_HINT: &str = "Queues every container with an update available; they update one at a time, and one that doesn't start is put back.";
pub const JOB_DAILY: &str = "Every day";
pub const JOB_WEEKLY: &str = "Every week";
pub const JOB_OFF: &str = "Off";
pub const JOB_ON: &str = "On";
pub const JOB_NO_WINDOW: &str = "Set an update window for this host first.";
pub const JOB_SET_WINDOW: &str = "Set its update window";
pub const JOB_NEVER: &str = "Not run yet";
pub const JOB_SAVE: &str = "Save";
pub const JOB_SAVED: &str = "Saved.";
pub const JOB_NOT_ALLOWED: &str = "This host doesn't allow it (see its allow words).";
pub const JOB_NO_MACHINES: &str = "No paired hosts yet.";
pub const JOBS_BACK: &str = "Back to Containers";

pub fn job_name(kind: crate::stacks::jobs::JobKind) -> &'static str {
    match kind {
        crate::stacks::jobs::JobKind::PruneImages => JOB_PRUNE,
        crate::stacks::jobs::JobKind::UpdateWindow => JOB_UPDATE,
    }
}

pub fn job_last(time: &str, result: &str) -> String {
    format!("Last run {time}: {result}")
}

pub fn job_pruned(removed: usize, freed: u64) -> String {
    crate::machines::words::prune_done(removed, freed)
}

pub fn job_queued(count: usize) -> String {
    match count {
        0 => "No updates to queue.".to_string(),
        1 => "Queued 1 update.".to_string(),
        _ => format!("Queued {count} updates."),
    }
}

/// Said after the count, so why a waiting update wasn't queued is there.
pub fn job_held(names: &[String]) -> String {
    let shown: Vec<&str> = names.iter().take(5).map(String::as_str).collect();
    let more = if names.len() > shown.len() {
        " and others"
    } else {
        ""
    };
    format!(
        " Left out, as it was put back last time: {}{more}. Press Update to try again.",
        shown.join(", ")
    )
}

pub fn job_failed(why: &str) -> String {
    format!("Didn't work: {why}")
}

/// "Scheduled job: remove unused images on nas: Removed 3 and freed 1.2 GB."
pub fn job_log(kind: crate::stacks::jobs::JobKind, machine: &str, result: &str) -> String {
    format!("{} on {machine}: {result}", job_name(kind).to_lowercase())
}

pub fn job_log_set(machine: &str, settings: &str) -> String {
    format!("scheduled jobs on {machine}: {settings}")
}

// C5 Task 14: an admin's own templates.
pub const TEMPLATE_MINE: &str = "Mine";
pub const TEMPLATES_MINE: &str = "Your templates on this host";
pub const TEMPLATES_MINE_NONE: &str = "None yet. Write one, or save a stack as one from its page.";
pub const TEMPLATES_MINE_OFF: &str = "This host doesn't keep templates: it needs stack_write in GHOSTSHIP_ALLOW and an up to date Ghostship.";
pub const TEMPLATE_WRITE: &str = "Write a template";
pub const TEMPLATE_CHANGE: &str = "Change the template";
pub const TEMPLATE_WRITE_HINT: &str = "The same form as the built-in templates (see the guide): format 1, a key (its file's name: lower-case letters, digits and -), a name, a description, a category, fields, and quadlet files and/or a compose text. Fill-ins are written {{key}}; {{stack}}, {{wanted_by}}, {{puid}} and {{pgid}} are filled in by Bottleship. The file is kept on this host, never in Bottleship.";
pub const TEMPLATE_KEY: &str = "Key";
pub const TEMPLATE_KEY_HINT: &str = "Its file's name on the host: lower-case letters, digits and -, at most 40, not a built-in template's.";
pub const TEMPLATE_TEXT: &str = "Template";
pub const TEMPLATE_SAVE: &str = "Save the template";
pub const TEMPLATE_REMOVE: &str = "Remove the template";
pub const TEMPLATE_NAME: &str = "Template name";
pub const TEMPLATE_KEPT_ON: &str = "Keep it on";
pub const TEMPLATE_FROM_BUTTON: &str = "Save as template";
pub const TEMPLATE_FROM_STACK_ABOUT: &str = "The stack's files become a template, kept as a file on the host you choose. The .env files stay out, and values Bottleship recognises as secrets (names like password, token or key, and addresses with a login in them) become password fields, made new each time the template is used.";
/// Shown as a warning above the button.
pub const TEMPLATE_CHECK_FILES: &str = "Check the stack's files first. A secret Bottleship can't recognise, such as one inside a command or under a plain name, goes into the template as it is, and a Co-Admin can read templates kept on your hosts.";
/// Refused for templates and copies alike.
pub const SECRET_KIND_REFUSED: &str = "This stack has a Kubernetes Secret file, which can't go into a template or to another host. Move those values into the host's own secrets first.";
pub const TEMPLATE_BAD_KEY: &str = "That key can't be used: lower-case letters, digits and -, at most 40, and not a built-in template's.";
pub const TEMPLATE_TOO_BIG: &str = "That template is too big: 48 KiB at most.";
pub const TEMPLATE_NOT_ONE: &str =
    "That isn't a template: it needs format 1, the same key as its file, and a name.";
pub const TEMPLATE_BAD_FIELD: &str = "A field's key is used twice, isn't lower-case letters, digits and _, is one Bottleship fills in itself, or a choice has no options.";
pub const TEMPLATE_NO_FILES: &str =
    "A template needs quadlet files (like app.container) or a compose text.";
pub const TEMPLATE_SECRET_HELP: &str = "Was a secret in the stack: left empty, a new one is made.";

/// The starter a new template's text begins as.
pub struct Starter {
    pub key: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub port: &'static str,
    pub file: &'static str,
    pub quadlet: &'static str,
    pub compose: &'static str,
}

pub const STARTER: Starter = Starter {
    key: "my-app",
    name: "My app",
    description: "A web app on the port you choose.",
    port: "Port",
    file: "my-app.container",
    quadlet: "[Unit]\nDescription={{stack}}\n\n[Container]\nImage=docker.io/library/nginx:1.27\nPublishPort={{port}}:80\n\n[Install]\nWantedBy={{wanted_by}}\n",
    compose: "services:\n  app:\n    image: docker.io/library/nginx:1.27\n    ports:\n      - target: 80\n        published: {{port}}\n",
};

pub fn template_edit(name: &str) -> String {
    format!("Change {name}")
}

pub fn template_from_stack_heading(stack: &str) -> String {
    format!("Save {stack} as a template")
}

pub fn template_from_stack_about(name: &str) -> String {
    format!("Made from the stack {name}.")
}

pub fn template_emptied(names: &str) -> String {
    format!(
        "These secret values were left empty in the compose list form, which can't take a filled-in value: {names}. Fill them in on the review page."
    )
}

pub fn template_saved_log(key: &str) -> String {
    format!("save the template {key}")
}

pub fn template_removed_log(key: &str) -> String {
    format!("remove the template {key}")
}
