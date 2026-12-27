//! Stacks (containers C3): quadlet and compose stacks Ghostship reads, and
//! writes and deploys only in its own folders. Two host-only allow words
//! gate it: `stack_read` (the files' full text, passwords and all) and
//! `stack_write` (writing, deploying and removing). Bottleship sends these
//! requests only to a Ghostship whose Hello lists the feature word, since an
//! older one ends the session on a message it doesn't know.

use serde::{Deserialize, Serialize};

pub mod check;
pub mod files;
pub mod powers;
pub mod reach;

/// Understands [`StacksAsk`] and [`StackReadRequest`].
pub const FEATURE_STACKS: &str = "stacks";
/// Understands [`StackWriteRequest`] and [`StackActRequest`] for quadlet
/// stacks.
pub const FEATURE_STACK_FILES: &str = "stack_files";
/// Can deploy compose stacks on Docker through the helper.
pub const FEATURE_COMPOSE_DEPLOY: &str = "compose_deploy";

/// How long a Deploy may spend downloading what its host lacks before it
/// starts the units (#686), on top of the stack change's own time.
pub const PRE_PULL_SECONDS: u64 = 10 * 60;

/// The most stacks in one answer.
pub const MAX_STACKS: usize = 200;
/// The most files in one stack.
pub const MAX_STACK_FILES: usize = 16;
/// The largest file read or written.
pub const MAX_FILE_BYTES: usize = 32 * 1024;
/// The most text in one write, all files together.
pub const MAX_WRITE_BYTES: usize = 40 * 1024;
/// The most warnings kept for one stack.
pub const MAX_WARNINGS: usize = 32;
/// The most systemd units listed for one stack.
pub const MAX_UNITS_PER_STACK: usize = 24;
/// The most lines of systemd's or the helper's words after a deploy.
pub const MAX_OUTPUT_LINES: usize = 40;
/// The name of the group of quadlet files on their own at the top of a
/// `GHOSTSHIP_QUADLETS` folder (no pod joins them). A slash, so no real
/// subfolder can have it.
pub const LOOSE_FILES: &str = "/";

/// Quadlet files for Podman under systemd, or a compose project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StackKind {
    Quadlet,
    Compose,
}

/// Which setting named the folder a stack is in: the person's own quadlet
/// and compose folders (read only), or Ghostship's own (written).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderRole {
    /// `GHOSTSHIP_QUADLETS`.
    Quadlets,
    /// `GHOSTSHIP_STACKS`.
    Stacks,
    /// `GHOSTSHIP_COMPOSE`.
    Compose,
    /// `GHOSTSHIP_COMPOSE_STACKS`.
    ComposeStacks,
}

impl FolderRole {
    /// Ghostship writes only in its own folders.
    pub fn writable(self) -> bool {
        matches!(self, Self::Stacks | Self::ComposeStacks)
    }
}

/// Where a stack is: the setting, which of its folders (from 0), and the
/// stack's name (its subfolder, or a pod's or project's name).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StackPlace {
    pub kind: StackKind,
    pub role: FolderRole,
    pub folder: u8,
    pub name: String,
}

/// The container engine on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    Podman,
    Docker,
    Unknown,
}

/// One file of a stack, without its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackFileInfo {
    pub name: String,
    /// `container`, `pod`, `network`, `volume`, `kube`, `image`, `env`,
    /// `yaml` or `compose`.
    pub kind: String,
    /// A keyed hash of the text: a write names the one it expects, so a file
    /// changed on the machine meanwhile is not overwritten.
    pub hmac: String,
    pub bytes: u32,
}

/// A systemd unit a stack's files make, and its state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackUnit {
    pub name: String,
    pub file: String,
    pub active: String,
    pub sub: String,
}

/// What a warning is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarningKind {
    /// A host folder mounted without `:z` or `:Z` on a machine with SELinux.
    SelinuxNoLabel,
    /// A system folder (like `/home` or `/etc`) mounted with a label, which
    /// would relabel it for the container.
    SelinuxSystemFolder,
    /// A name that clashes with another stack's or a unit's.
    NameClash,
    /// Something Bottleship can show but not change.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackWarning {
    pub kind: WarningKind,
    pub file: String,
    pub detail: String,
}

/// One stack, as listed: never any file's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackSummary {
    pub place: StackPlace,
    /// In Ghostship's own folders, with `stack_write` allowed.
    pub writable: bool,
    /// Holds Ghostship itself, or a container marked protected: never
    /// written or stopped from Bottleship.
    pub protected: bool,
    /// A previous version is kept, so Undo can put it back.
    pub previous: bool,
    pub files: Vec<StackFileInfo>,
    pub units: Vec<StackUnit>,
    /// The names of its containers that are running or stopped now.
    pub containers: Vec<String>,
    pub warnings: Vec<StackWarning>,
}

/// List the stacks; answered with [`StacksPage`]s.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StacksAsk {
    pub id: u64,
    pub at: i64,
}

/// One page of the stacks list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StacksPage {
    pub id: u64,
    pub at: i64,
    pub page: u32,
    pub pages: u32,
    /// More than [`MAX_STACKS`], or the pages' budget, was left out.
    #[serde(default)]
    pub truncated: bool,
    pub engine: Engine,
    /// Whether SELinux is on; `None` when the engine didn't say.
    pub selinux: Option<bool>,
    pub stacks: Vec<StackSummary>,
    /// The folders of the machine a stack may mount besides its own
    /// (`GHOSTSHIP_STACK_BIND_ROOTS`), so Bottleship previews the same
    /// checks.
    #[serde(default)]
    pub bind_roots: Vec<String>,
}

/// The full text of one stack's files; needs `stack_read`. Answered with
/// [`StackFilesPage`]s, or a `Result` saying why not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StackReadRequest {
    pub id: u64,
    pub at: i64,
    pub place: StackPlace,
}

/// One file's name and text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StackFile {
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackFilesPage {
    pub id: u64,
    pub page: u32,
    pub pages: u32,
    pub files: Vec<StackFile>,
}

/// A file as the editor saw it: written only if it is still so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StackFileMark {
    pub name: String,
    pub hmac: String,
}

/// Write a stack's files (new or changed) and remove others, in one go;
/// needs `stack_write`. Refused, with nothing written, when any file fails
/// a check or no longer matches `expect`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StackWriteRequest {
    pub id: u64,
    pub at: i64,
    pub place: StackPlace,
    pub files: Vec<StackFile>,
    pub remove: Vec<String>,
    /// Every file of the stack as it was read; empty for a new stack.
    pub expect: Vec<StackFileMark>,
    /// Deploy right after writing.
    pub deploy: bool,
    /// When the deploy fails, put the previous version back.
    pub put_back_on_failure: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StackAction {
    Deploy,
    Start,
    Stop,
    Restart,
    /// Put the previous version back and deploy it.
    Undo,
    /// Stop the stack, then remove its files (one previous version kept).
    Remove,
}

impl StackAction {
    /// Whether it starts files that may name an image the host lacks, so it
    /// may first spend [`PRE_PULL_SECONDS`] downloading.
    #[must_use]
    pub fn may_download(self) -> bool {
        matches!(self, Self::Deploy | Self::Undo)
    }
}

/// Act on a whole stack; needs `stack_write`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StackActRequest {
    pub id: u64,
    pub at: i64,
    pub place: StackPlace,
    pub action: StackAction,
    /// Every file of the stack as Bottleship last saw it: Undo and Remove
    /// go ahead only if the stack is still so.
    #[serde(default)]
    pub expect: Vec<StackFileMark>,
}

/// What a write or an action did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackDone {
    pub id: u64,
    pub ok: bool,
    pub message: String,
    /// The files written or removed, as host watch keeps them, so host watch
    /// doesn't raise its own alert for a change Bottleship asked for.
    pub watched: Vec<crate::hostwatch::WatchedFile>,
    /// The stack as it is now; `None` once removed.
    pub summary: Option<StackSummary>,
    /// systemd's or the helper's words, at most [`MAX_OUTPUT_LINES`].
    pub output: Vec<String>,
}

/// Which machine and which account a Ghostship runs as, so Bottleship can
/// group several rootless Ghostships on one machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    /// The first 16 hex digits of a hash of the machine's id: the same for
    /// every Ghostship on the machine, and not the id itself.
    pub host: String,
    /// The account's name, or its number when it has none.
    pub account: String,
    pub rootless: bool,
}

/// Pages of the stacks list, each at most the inventory's
/// [`crate::inventory::PAGE_BUDGET`] of JSON, at most
/// [`crate::inventory::MAX_PAGES`]; at least one page (an empty list is
/// still an answer). A stack too big for a page alone is left out and every
/// page says `truncated`, as when `cut` says the list was already cut.
pub fn stacks_pages(
    id: u64,
    at: i64,
    engine: Engine,
    selinux: Option<bool>,
    stacks: Vec<StackSummary>,
    cut: bool,
) -> Vec<StacksPage> {
    let page_of = |stacks: Vec<StackSummary>| StacksPage {
        id,
        at,
        page: 0,
        pages: 0,
        truncated: false,
        engine,
        selinux,
        stacks,
        bind_roots: Vec::new(),
    };
    let mut truncated = cut || stacks.len() > MAX_STACKS;
    let mut out: Vec<StacksPage> = Vec::new();
    let mut current: Vec<StackSummary> = Vec::new();
    for stack in stacks.into_iter().take(MAX_STACKS) {
        current.push(stack);
        if fits(&page_of(current.clone())) {
            continue;
        }
        let Some(last) = current.pop() else { continue };
        if !current.is_empty() {
            out.push(page_of(std::mem::take(&mut current)));
        }
        if fits(&page_of(vec![last.clone()])) {
            current.push(last);
        } else {
            truncated = true;
        }
    }
    if !current.is_empty() || out.is_empty() {
        out.push(page_of(current));
    }
    number(&mut out, truncated, |page, index, count, cut| {
        page.page = index;
        page.pages = count;
        page.truncated = cut;
    });
    out
}

/// Pages of a stack's files, as [`stacks_pages`]. A file is at most
/// [`MAX_FILE_BYTES`], so each fits a page alone.
pub fn files_pages(id: u64, files: Vec<StackFile>) -> Vec<StackFilesPage> {
    let page_of = |files: Vec<StackFile>| StackFilesPage {
        id,
        page: 0,
        pages: 0,
        files,
    };
    let mut out: Vec<StackFilesPage> = Vec::new();
    let mut current: Vec<StackFile> = Vec::new();
    for file in files.into_iter().take(MAX_STACK_FILES) {
        current.push(file);
        if fits(&page_of(current.clone())) {
            continue;
        }
        let Some(last) = current.pop() else { continue };
        if !current.is_empty() {
            out.push(page_of(std::mem::take(&mut current)));
        }
        if fits(&page_of(vec![last.clone()])) {
            current.push(last);
        }
    }
    if !current.is_empty() || out.is_empty() {
        out.push(page_of(current));
    }
    number(&mut out, false, |page, index, count, _| {
        page.page = index;
        page.pages = count;
    });
    out
}

fn fits<T: Serialize>(page: &T) -> bool {
    serde_json::to_vec(page).is_ok_and(|json| json.len() <= crate::inventory::PAGE_BUDGET)
}

/// Cuts to the most pages and numbers them.
fn number<T>(pages: &mut Vec<T>, cut: bool, mut set: impl FnMut(&mut T, u32, u32, bool)) {
    let most = usize::try_from(crate::inventory::MAX_PAGES).unwrap_or(16);
    let cut = cut || pages.len() > most;
    pages.truncate(most);
    let count = u32::try_from(pages.len()).unwrap_or(crate::inventory::MAX_PAGES);
    for (index, page) in pages.iter_mut().enumerate() {
        set(page, u32::try_from(index).unwrap_or(0), count, cut);
    }
}

#[cfg(test)]
#[path = "../stacks_tests.rs"]
mod tests;
