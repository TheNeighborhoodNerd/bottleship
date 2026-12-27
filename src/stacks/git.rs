//! Containers C4 (spec section 11): a stack Bottleship may change,
//! redeployed from a Git repository. Only the stack's files are taken from
//! the repository's branch: nothing in it is run and images are never
//! built. The first version waits for an admin; later ones deploy on their
//! own (with `put_back_on_failure`) unless they ask for more power than the
//! approved one, fail the checks, or can't be converted. Then they are held
//! for an admin too. Only hashes of versions are kept, never a file's text.

use std::io::Cursor;

use ghostship_proto::stacks::check::file_name_ok;
use ghostship_proto::stacks::{
    FolderRole, MAX_FILE_BYTES, MAX_STACK_FILES, StackFile, StackKind, StackPlace,
};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

use super::review;
use super::store::{kind_of, kind_word, role_of, role_word};
use crate::gitpublish::{HostKind, Repository};
use crate::sites::zip;

/// The biggest branch archive downloaded for a stack (Decided, 2026-12-12).
pub const MAX_STACK_ARCHIVE: usize = 16 * 1024 * 1024;

/// How often Bottleship may look for a new version, in minutes. `None`
/// (stored as NULL) means only when the Git host's webhook says.
pub const EVERY_CHOICES: [i64; 5] = [5, 15, 60, 360, 1440];

/// What the secrets are sealed for, with the source's id: different from
/// Git publishing's purposes, so one can never be opened as the other.
pub const SECRET: &str = "stack-secret";
pub const READ_TOKEN: &str = "stack-read-token";

/// Entries a branch archive may hold, folders included: a repository with
/// more than this is not one made for a stack.
const MAX_ENTRIES: usize = 4096;

/// The activity log's subject for setting a source up and taking it away.
pub const LOG_SUBJECT: &str = "stack from Git";

/// A stack's Git source, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackGit {
    pub id: i64,
    pub machine: String,
    pub place: StackPlace,
    pub repository: Repository,
    pub branch: String,
    /// The folder in the repository ('' for its top).
    pub path: String,
    pub hook_secret: Vec<u8>,
    pub read_token: Option<Vec<u8>>,
    /// `None`: only the webhook.
    pub every_minutes: Option<i64>,
    pub approved_hash: Option<Vec<u8>>,
    /// The power lines the approved version had (see [`power_lines`]).
    pub approved_powers: Vec<String>,
    pub held_hash: Option<Vec<u8>>,
    pub held_reason: Option<String>,
    pub last_at: Option<i64>,
    pub last_result: Option<String>,
    pub set_by: Option<i64>,
}

const COLUMNS: &str = "id, machine_id, kind, role, folder, name, host_kind, repository, branch,
     path, hook_secret, read_token, every_minutes, approved_hash, approved_powers, held_hash,
     held_reason, last_at, last_result, set_by";

fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<StackGit>> {
    let kind: String = row.get(2)?;
    let role: String = row.get(3)?;
    let host: String = row.get(6)?;
    let repository: String = row.get(7)?;
    let (Some(kind), Some(role), Some(repository)) = (
        kind_of(&kind),
        role_of(&role),
        HostKind::from_key(&host).and_then(|host| Repository::parse(host, &repository)),
    ) else {
        return Ok(None);
    };
    let folder: i64 = row.get(4)?;
    let powers: String = row.get(14)?;
    Ok(Some(StackGit {
        id: row.get(0)?,
        machine: row.get(1)?,
        place: StackPlace {
            kind,
            role,
            folder: u8::try_from(folder).unwrap_or(0),
            name: row.get(5)?,
        },
        repository,
        branch: row.get(8)?,
        path: row.get(9)?,
        hook_secret: row.get(10)?,
        read_token: row.get(11)?,
        every_minutes: row.get(12)?,
        approved_hash: row.get(13)?,
        approved_powers: serde_json::from_str(&powers).unwrap_or_default(),
        held_hash: row.get(15)?,
        held_reason: row.get(16)?,
        last_at: row.get(17)?,
        last_result: row.get(18)?,
        set_by: row.get(19)?,
    }))
}

/// The Git source of one stack, if it has one.
pub fn of_stack(
    db: &Connection,
    machine: &str,
    place: &StackPlace,
) -> rusqlite::Result<Option<StackGit>> {
    let found = db
        .prepare(&format!(
            "SELECT {COLUMNS} FROM stack_git
             WHERE machine_id = ?1 AND kind = ?2 AND role = ?3 AND folder = ?4 AND name = ?5"
        ))?
        .query_row(
            params![
                machine,
                kind_word(place.kind),
                role_word(place.role),
                i64::from(place.folder),
                place.name
            ],
            from_row,
        )
        .optional()?;
    Ok(found.flatten())
}

/// A Git source by its id (the webhook's address).
pub fn by_id(db: &Connection, id: i64) -> rusqlite::Result<Option<StackGit>> {
    let found = db
        .prepare(&format!("SELECT {COLUMNS} FROM stack_git WHERE id = ?1"))?
        .query_row([id], from_row)
        .optional()?;
    Ok(found.flatten())
}

/// The sources that check on their own and whose time has come at `now`.
pub fn due(db: &Connection, now: i64) -> rusqlite::Result<Vec<i64>> {
    db.prepare(
        "SELECT id FROM stack_git
         WHERE every_minutes IS NOT NULL
           AND (last_at IS NULL OR last_at + every_minutes * 60 <= ?1)
         ORDER BY coalesce(last_at, 0), id",
    )?
    .query_map([now], |row| row.get(0))?
    .collect()
}

/// What an admin types to set a source up.
#[derive(Debug, Clone)]
pub struct Setup<'a> {
    pub machine: &'a str,
    pub place: &'a StackPlace,
    pub repository: &'a Repository,
    pub branch: &'a str,
    pub path: &'a str,
    pub every_minutes: Option<i64>,
    pub set_by: i64,
}

/// Sets a stack's Git source up, or changes it. A changed repository,
/// branch or folder starts over: nothing is approved until an admin
/// approves its first version. Gives the source's id.
pub fn save(
    db: &Connection,
    setup: &Setup<'_>,
    hook_secret: &[u8],
    read_token: Option<&[u8]>,
) -> rusqlite::Result<i64> {
    let place = setup.place;
    db.execute(
        "INSERT INTO stack_git (machine_id, kind, role, folder, name, host_kind, repository,
             branch, path, hook_secret, read_token, every_minutes, set_by)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT (machine_id, kind, role, folder, name) DO UPDATE SET
             approved_hash = CASE WHEN host_kind = excluded.host_kind
                     AND repository = excluded.repository AND branch = excluded.branch
                     AND path = excluded.path
                 THEN approved_hash END,
             approved_powers = CASE WHEN host_kind = excluded.host_kind
                     AND repository = excluded.repository AND branch = excluded.branch
                     AND path = excluded.path
                 THEN approved_powers ELSE '[]' END,
             host_kind = excluded.host_kind, repository = excluded.repository,
             branch = excluded.branch, path = excluded.path,
             hook_secret = excluded.hook_secret, read_token = excluded.read_token,
             every_minutes = excluded.every_minutes, set_by = excluded.set_by,
             held_hash = NULL, held_reason = NULL",
        params![
            setup.machine,
            kind_word(place.kind),
            role_word(place.role),
            i64::from(place.folder),
            place.name,
            setup.repository.kind.key(),
            setup.repository.shown(),
            setup.branch,
            setup.path,
            hook_secret,
            read_token,
            setup.every_minutes,
            setup.set_by,
        ],
    )?;
    db.query_row(
        "SELECT id FROM stack_git
         WHERE machine_id = ?1 AND kind = ?2 AND role = ?3 AND folder = ?4 AND name = ?5",
        params![
            setup.machine,
            kind_word(place.kind),
            role_word(place.role),
            i64::from(place.folder),
            place.name
        ],
        |row| row.get(0),
    )
}

pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM stack_git WHERE id = ?1", [id])?;
    Ok(())
}

/// Notes when a check ran and how it went.
/// Ghostship's words when a deploy failed and it put the last version back
/// (`ghostship/src/stack_change.rs`: "..., so the last version was put back.").
pub const GHOSTSHIP_PUT_BACK: &str = "was put back";

/// Stores a source's sealed webhook secret and read token (sealed for its
/// id, so they are written once the id is known).
pub fn store_sealed(
    db: &Connection,
    id: i64,
    hook_secret: &[u8],
    read_token: Option<&[u8]>,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE stack_git SET hook_secret = ?2, read_token = ?3 WHERE id = ?1",
        params![id, hook_secret, read_token],
    )?;
    Ok(())
}

pub fn note_check(db: &Connection, id: i64, at: i64, result: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE stack_git SET last_at = ?2, last_result = ?3 WHERE id = ?1",
        params![id, at, super::clean(result, 300)],
    )?;
    Ok(())
}

/// The version deployed (by an admin, or on its own) becomes the approved
/// one, with what it was allowed to do.
pub fn approve(db: &Connection, id: i64, hash: &[u8], powers: &[String]) -> rusqlite::Result<()> {
    let powers = serde_json::to_string(powers).unwrap_or_else(|_| "[]".to_string());
    db.execute(
        "UPDATE stack_git SET approved_hash = ?2, approved_powers = ?3,
             held_hash = NULL, held_reason = NULL
         WHERE id = ?1",
        params![id, hash, powers],
    )?;
    Ok(())
}

/// A version waits for an admin, and why.
pub fn hold(db: &Connection, id: i64, hash: &[u8], reason: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE stack_git SET held_hash = ?2, held_reason = ?3 WHERE id = ?1",
        params![id, hash, super::clean(reason, 300)],
    )?;
    Ok(())
}

// ------------------------------------------------------------ files

/// Why a branch archive gave no stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Not a zip Bottleship reads (damaged, locked, odd names).
    Zip,
    /// No stack file directly in the folder.
    NoFiles,
    /// More than [`MAX_STACK_FILES`] stack files.
    TooMany,
    /// A file bigger than [`MAX_FILE_BYTES`].
    TooBig(String),
    /// A file that isn't text.
    NotText(String),
}

/// The stack's files in a branch archive: only the files directly in
/// `path` (under the archive's one top folder) whose names pass Ghostship's
/// file checks for `kind`. Everything else in the repository is left out,
/// and so is a `.env`: the stack's own holds the host's values.
pub fn files_from_zip(
    bytes: &[u8],
    path: &str,
    kind: StackKind,
) -> Result<Vec<StackFile>, Refused> {
    let mut opened = zip::open(
        Cursor::new(bytes),
        zip::Limits {
            max_entries: MAX_ENTRIES,
        },
    )
    .map_err(|_| Refused::Zip)?;
    let path = path.trim_matches('/');
    if !path.is_empty() {
        opened.keep_folder(path);
    }
    let entries: Vec<zip::ZipEntry> = opened
        .entries()
        .iter()
        .filter(|entry| {
            !entry.path.contains('/') && entry.path != ".env" && file_name_ok(&entry.path, kind)
        })
        .cloned()
        .collect();
    if entries.is_empty() {
        return Err(Refused::NoFiles);
    }
    if entries.len() > MAX_STACK_FILES {
        return Err(Refused::TooMany);
    }
    let mut files = Vec::with_capacity(entries.len());
    for entry in &entries {
        if !usize::try_from(entry.unpacked).is_ok_and(|size| size <= MAX_FILE_BYTES) {
            return Err(Refused::TooBig(entry.path.clone()));
        }
        let mut data = Vec::new();
        opened
            .unpack_into(entry, &mut data)
            .map_err(|_| Refused::Zip)?;
        let text = String::from_utf8(data).map_err(|_| Refused::NotText(entry.path.clone()))?;
        files.push(StackFile {
            name: entry.path.clone(),
            text,
        });
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

/// One version's hash: SHA-256 over the files sorted by name, each as
/// `name \0 text \0`.
pub fn version_hash(files: &[StackFile]) -> Vec<u8> {
    let mut sorted: Vec<&StackFile> = files.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut hasher = Sha256::new();
    for file in sorted {
        hasher.update(file.name.as_bytes());
        hasher.update(b"\0");
        hasher.update(file.text.as_bytes());
        hasher.update(b"\0");
    }
    hasher.finalize().to_vec()
}

/// What a version lets its containers do, without the file names (a file
/// renamed doesn't ask for more): one line per power, sorted, no repeats.
/// A version that holds any power also has a line for the rest of each
/// file ([`rest_line`]).
/// Every folder of the machine it mounts counts too, and whether it may
/// write there: with `stack_powers` a stack may mount any folder, so a
/// version that swaps `/etc/nginx` for `/etc/ssh`, or makes a read-only
/// folder writable, waits for an admin instead of deploying on its own.
pub fn power_lines(files: &[StackFile]) -> Vec<String> {
    let kind = if files.iter().any(|file| file.name == "compose.yaml") {
        StackKind::Compose
    } else {
        StackKind::Quadlet
    };
    let mut lines: Vec<String> = files
        .iter()
        .flat_map(review::powers)
        .map(|power| format!("{power:?}"))
        .collect();
    for (source, read_only) in ghostship_proto::stacks::powers::bind_mounts(kind, files) {
        lines.push(format!("Mounts {source}"));
        if !read_only {
            lines.push(format!("Writes {source}"));
        }
    }
    // The powers above are the ones the review names. A version must not
    // slip one past by a spelling they don't know (2026-12-24), so:
    if asks_for_power(kind, files) {
        lines.extend(files.iter().filter_map(rest_line));
    }
    lines.sort();
    lines.dedup();
    lines
}

/// Whether a version asks for any power at all: its files as Ghostship
/// checks them on a host without `stack_powers`. The folders it mounts are
/// let through, since each is a line of its own in [`power_lines`]. A
/// version that passes asks for nothing; one that doesn't holds a power
/// somewhere, known to the review or not.
fn asks_for_power(kind: StackKind, files: &[StackFile]) -> bool {
    use ghostship_proto::stacks::check::{check_compose_files, check_quadlet_files};
    use ghostship_proto::stacks::powers::{Limits, bind_mounts};
    let folders: Vec<String> = bind_mounts(kind, files)
        .into_iter()
        .map(|(source, _)| source)
        .collect();
    let limits = Limits::new(&[], &folders);
    match kind {
        StackKind::Quadlet => check_quadlet_files(files, &limits),
        StackKind::Compose => check_compose_files(files, &limits),
    }
    .is_err()
}

/// Quadlet keys a later version may change freely in a stack that holds
/// powers: what runs and how it is reached, never what it may do to the
/// host.
const FREE_QUADLET_KEYS: [&str; 9] = [
    "Image",
    "Environment",
    "PublishPort",
    "Exec",
    "HealthCmd",
    "HealthInterval",
    "HealthRetries",
    "HealthStartPeriod",
    "HealthTimeout",
];
/// The same for a compose service.
const FREE_COMPOSE_KEYS: [&str; 5] = ["image", "environment", "ports", "command", "healthcheck"];

/// One file of a version that holds powers, as a power line: a hash of
/// everything in it but the free keys. So in such a stack only those keys
/// change without an admin; any other change, in any spelling, waits.
/// (`.env` files only fill values the checks let them fill.)
fn rest_line(file: &StackFile) -> Option<String> {
    use ghostship_proto::stacks::files::{entries, file_kind};
    let mut hasher = Sha256::new();
    match file_kind(&file.name) {
        Some("env") => return None,
        Some("compose") => match compose_rest(&file.text) {
            Some(rest) => hasher.update(rest.as_bytes()),
            None => hasher.update(file.text.as_bytes()),
        },
        // A pod's YAML, or a file of no known kind: all of it.
        Some("yaml") | None => hasher.update(file.text.as_bytes()),
        Some(_) => {
            for entry in entries(&file.text) {
                if entry.section == "Container" && FREE_QUADLET_KEYS.contains(&entry.key.as_str()) {
                    continue;
                }
                for part in [&entry.section, &entry.key, &entry.value] {
                    hasher.update(part.as_bytes());
                    hasher.update(b"\0");
                }
            }
        }
    }
    let hash: String = hasher
        .finalize()
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Some(format!("Rest {hash}"))
}

/// A compose file without its services' free keys, or `None` if it doesn't
/// read as one document with services.
fn compose_rest(text: &str) -> Option<String> {
    use yaml_rust2::{Yaml, YamlLoader};
    let mut documents = YamlLoader::load_from_str(text).ok()?;
    if documents.len() != 1 {
        return None;
    }
    let Yaml::Hash(top) = &mut documents[0] else {
        return None;
    };
    let Some(Yaml::Hash(services)) = top.get_mut(&Yaml::String("services".to_string())) else {
        return None;
    };
    for (_, service) in services.iter_mut() {
        if let Yaml::Hash(service) = service {
            for key in FREE_COMPOSE_KEYS {
                service.remove(&Yaml::String(key.to_string()));
            }
        }
    }
    Some(format!("{:?}", documents[0]))
}

/// The files to deploy from a version: as they are, or, for a quadlet stack
/// whose folder in Git holds `compose.yaml`, converted on each deploy with
/// the same rules as Convert (spec 11). A repository's `.env` is left out
/// before this ([`files_from_zip`]), so it fills none of the variables. Gives
/// why a version can't be converted.
pub fn ready_files(
    files: &[StackFile],
    place: &StackPlace,
    rootless: bool,
) -> Result<Vec<StackFile>, String> {
    let compose = files.iter().find(|file| file.name == "compose.yaml");
    let (StackKind::Quadlet, Some(compose)) = (place.kind, compose) else {
        return Ok(files.to_vec());
    };
    let env = files
        .iter()
        .find(|file| file.name == ".env")
        .map(|file| file.text.as_str());
    let converted = super::convert::convert(
        &place.name,
        &place.name,
        &compose.text,
        env,
        rootless,
        false,
    );
    if converted.refused.is_empty() {
        Ok(converted.files)
    } else {
        Err(converted.refused.join("; "))
    }
}

/// The whole stack as it will be: the machine's files, with the version's
/// files written over them. Files only on the machine stay (a `.env` with
/// passwords made by a template, say): Git adds and changes, never removes.
pub fn merge(before: &[StackFile], version: &[StackFile]) -> Vec<StackFile> {
    let mut out: Vec<StackFile> = before
        .iter()
        .filter(|old| !version.iter().any(|new| new.name == old.name))
        .cloned()
        .collect();
    out.extend(version.iter().cloned());
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The files of `files` that differ from `before`: what is sent.
pub fn changed(before: &[StackFile], files: &[StackFile]) -> Vec<StackFile> {
    files
        .iter()
        .filter(|file| {
            before
                .iter()
                .find(|old| old.name == file.name)
                .is_none_or(|old| old.text != file.text)
        })
        .cloned()
        .collect()
}

// ------------------------------------------------------------ deciding

/// Whether a failed deploy is in the activity log already. A `.env` on the
/// host that stops one stops every check's the same way (a Ghostship from
/// before 2026-12-26, or a `.env` the checks refuse): once is enough.
pub fn told_already(last_result: Option<&str>, result: &str, said: &str) -> bool {
    let about_dot_env =
        said == crate::machines::words::STACK_DOT_ENV_OLD || said.starts_with(".env ");
    about_dot_env && last_result == Some(result)
}

/// Why a version waits for an admin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    /// Nothing approved yet.
    First,
    /// It asks for more power than the approved version.
    Powers,
    /// It couldn't be converted (compose on a Podman machine).
    Convert(String),
    /// Bottleship's preview of Ghostship's checks refused it.
    Refused(String),
}

/// What to do with a version just downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The approved version, or the one already waiting: nothing to do.
    Unchanged,
    /// The admin who set it up isn't an admin any more: nothing happens
    /// until another sets it up again.
    Stopped,
    Hold(Held),
    Deploy,
}

/// Decides what happens to a downloaded version. `ready` is the files as
/// they would be deployed (after any conversion) or why they can't be;
/// `checks` is the preview of Ghostship's checks on them.
pub fn decide(
    source: &StackGit,
    hash: &[u8],
    ready: &Result<Vec<StackFile>, String>,
    checks: Option<&str>,
    still_admin: bool,
) -> Decision {
    if source.approved_hash.as_deref() == Some(hash) || source.held_hash.as_deref() == Some(hash) {
        return Decision::Unchanged;
    }
    if !still_admin {
        return Decision::Stopped;
    }
    if source.approved_hash.is_none() {
        return Decision::Hold(Held::First);
    }
    let files = match ready {
        Ok(files) => files,
        Err(why) => return Decision::Hold(Held::Convert(why.clone())),
    };
    if let Some(why) = checks {
        return Decision::Hold(Held::Refused(why.to_string()));
    }
    let more = power_lines(files)
        .into_iter()
        .any(|line| !source.approved_powers.contains(&line));
    if more {
        return Decision::Hold(Held::Powers);
    }
    Decision::Deploy
}

/// Whether a stack's folder may have a Git source: only the folders
/// Bottleship writes stacks into.
pub fn role_ok(role: FolderRole) -> bool {
    matches!(role, FolderRole::Stacks | FolderRole::ComposeStacks)
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
