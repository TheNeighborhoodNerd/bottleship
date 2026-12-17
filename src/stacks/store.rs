//! Each machine's stacks as last listed, its seat, and notes on where a
//! stack came from. Never any file's text.

use ghostship_proto::stacks::{
    Engine, FolderRole, MAX_STACK_FILES, MAX_STACKS, MAX_UNITS_PER_STACK, MAX_WARNINGS, Seat,
    StackKind, StackPlace, StackSummary, StacksPage,
};
use rusqlite::{Connection, OptionalExtension};

use super::clean;

/// One machine's stacks, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredStacks {
    pub at: i64,
    pub engine: Engine,
    pub selinux: Option<bool>,
    pub stacks: Vec<StackSummary>,
    pub truncated: bool,
    /// `GHOSTSHIP_STACK_BIND_ROOTS`, as the machine said (only plain,
    /// allowed roots kept).
    pub bind_roots: Vec<String>,
}

fn engine_word(engine: Engine) -> &'static str {
    match engine {
        Engine::Podman => "podman",
        Engine::Docker => "docker",
        Engine::Unknown => "unknown",
    }
}

fn engine_of(word: &str) -> Engine {
    match word {
        "podman" => Engine::Podman,
        "docker" => Engine::Docker,
        _ => Engine::Unknown,
    }
}

pub fn kind_word(kind: StackKind) -> &'static str {
    match kind {
        StackKind::Quadlet => "quadlet",
        StackKind::Compose => "compose",
    }
}

pub fn role_word(role: FolderRole) -> &'static str {
    match role {
        FolderRole::Quadlets => "quadlets",
        FolderRole::Stacks => "stacks",
        FolderRole::Compose => "compose",
        FolderRole::ComposeStacks => "compose_stacks",
    }
}

pub fn kind_of(word: &str) -> Option<StackKind> {
    match word {
        "quadlet" => Some(StackKind::Quadlet),
        "compose" => Some(StackKind::Compose),
        _ => None,
    }
}

pub fn role_of(word: &str) -> Option<FolderRole> {
    match word {
        "quadlets" => Some(FolderRole::Quadlets),
        "stacks" => Some(FolderRole::Stacks),
        "compose" => Some(FolderRole::Compose),
        "compose_stacks" => Some(FolderRole::ComposeStacks),
        _ => None,
    }
}

/// A summary from a Ghostship, made safe: short names, lists capped.
pub fn cleaned(summary: &StackSummary) -> StackSummary {
    let mut out = summary.clone();
    out.place.name = clean(&out.place.name, 64);
    out.files.truncate(MAX_STACK_FILES);
    for file in &mut out.files {
        file.name = clean(&file.name, 64);
        file.kind = clean(&file.kind, 16);
        file.hmac = clean(&file.hmac, 64);
    }
    out.units.truncate(MAX_UNITS_PER_STACK);
    for unit in &mut out.units {
        unit.name = clean(&unit.name, 128);
        unit.file = clean(&unit.file, 64);
        unit.active = clean(&unit.active, 20);
        unit.sub = clean(&unit.sub, 20);
    }
    out.containers.truncate(64);
    for name in &mut out.containers {
        *name = clean(name, 128);
    }
    out.warnings.truncate(MAX_WARNINGS);
    for warning in &mut out.warnings {
        warning.file = clean(&warning.file, 64);
        warning.detail = clean(&warning.detail, 200);
    }
    out
}

/// Keeps a whole stacks answer (every page) for `machine`, replacing the
/// last one.
pub fn save(
    db: &Connection,
    machine: &str,
    pages: &[StacksPage],
    now: i64,
) -> rusqlite::Result<()> {
    let Some(first) = pages.first() else {
        return Ok(());
    };
    let stacks: Vec<StackSummary> = pages
        .iter()
        .flat_map(|page| page.stacks.iter())
        .take(MAX_STACKS)
        .map(cleaned)
        .collect();
    let truncated = pages.iter().any(|page| page.truncated);
    let report = serde_json::to_string(&stacks).unwrap_or_else(|_| "[]".to_string());
    let roots = ghostship_proto::stacks::powers::Limits::new(&[], &first.bind_roots).bind_roots;
    let roots = serde_json::to_string(&roots).unwrap_or_else(|_| "[]".to_string());
    db.execute(
        "INSERT INTO machine_stacks (machine_id, at, engine, selinux, report, truncated, bind_roots)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (machine_id) DO UPDATE SET at = excluded.at, engine = excluded.engine,
           selinux = excluded.selinux, report = excluded.report, truncated = excluded.truncated,
           bind_roots = excluded.bind_roots",
        (
            machine,
            now,
            engine_word(first.engine),
            first.selinux,
            report,
            truncated,
            roots,
        ),
    )?;
    Ok(())
}

/// Replaces one stack in the stored list (after a write or an action), or
/// drops it when `summary` is `None` (removed).
pub fn replace_one(
    db: &Connection,
    machine: &str,
    place: &StackPlace,
    summary: Option<&StackSummary>,
) -> rusqlite::Result<()> {
    let Some(mut stored) = get(db, machine)? else {
        return Ok(());
    };
    stored.stacks.retain(|stack| stack.place != *place);
    if let Some(summary) = summary {
        stored.stacks.push(cleaned(summary));
    }
    let report = serde_json::to_string(&stored.stacks).unwrap_or_else(|_| "[]".to_string());
    db.execute(
        "UPDATE machine_stacks SET report = ?2 WHERE machine_id = ?1",
        (machine, report),
    )?;
    Ok(())
}

pub fn get(db: &Connection, machine: &str) -> rusqlite::Result<Option<StoredStacks>> {
    db.query_row(
        "SELECT at, engine, selinux, report, truncated, bind_roots FROM machine_stacks WHERE machine_id = ?1",
        [machine],
        |row| {
            let report: String = row.get(3)?;
            let engine: String = row.get(1)?;
            Ok(StoredStacks {
                at: row.get(0)?,
                engine: engine_of(&engine),
                selinux: row.get(2)?,
                stacks: serde_json::from_str(&report).unwrap_or_default(),
                truncated: row.get(4)?,
                bind_roots: serde_json::from_str(&row.get::<_, String>(5)?).unwrap_or_default(),
            })
        },
    )
    .optional()
}

/// No longer allowed (`containers`) or understood: its stacks go.
pub fn forget(db: &Connection, machine: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM machine_stacks WHERE machine_id = ?1",
        [machine],
    )?;
    Ok(())
}

/// Where a stack came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Hand,
    Template,
    Git,
    Convert,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Self::Hand => "hand",
            Self::Template => "template",
            Self::Git => "git",
            Self::Convert => "convert",
        }
    }
}

/// Notes that a stack was written from Bottleship (kept on later writes).
pub fn note(
    db: &Connection,
    machine: &str,
    place: &StackPlace,
    source: Source,
    template: Option<&str>,
    by: Option<i64>,
    now: i64,
) -> rusqlite::Result<()> {
    let template = template.filter(|key| key.len() <= 64);
    db.execute(
        "INSERT INTO stack_notes (machine_id, kind, role, folder, name, source, template_key, made_by, made_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (machine_id, kind, role, folder, name) DO NOTHING",
        (
            machine,
            kind_word(place.kind),
            role_word(place.role),
            place.folder,
            &place.name,
            source.word(),
            template,
            by,
            now,
        ),
    )?;
    Ok(())
}

/// The outcome of the latest action on a stack.
pub fn note_result(
    db: &Connection,
    machine: &str,
    place: &StackPlace,
    result: &str,
    now: i64,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE stack_notes SET last_action_at = ?6, last_result = ?7
          WHERE machine_id = ?1 AND kind = ?2 AND role = ?3 AND folder = ?4 AND name = ?5",
        (
            machine,
            kind_word(place.kind),
            role_word(place.role),
            place.folder,
            &place.name,
            now,
            clean(result, 300),
        ),
    )?;
    Ok(())
}

/// The app template a stack was made from, if one was.
pub fn template_of(
    db: &Connection,
    machine: &str,
    place: &StackPlace,
) -> rusqlite::Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT template_key FROM stack_notes
              WHERE machine_id = ?1 AND kind = ?2 AND role = ?3 AND folder = ?4 AND name = ?5",
            (
                machine,
                kind_word(place.kind),
                role_word(place.role),
                place.folder,
                &place.name,
            ),
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// Where a stack came from, if Bottleship wrote it.
pub fn source_of(
    db: &Connection,
    machine: &str,
    place: &StackPlace,
) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT source FROM stack_notes
          WHERE machine_id = ?1 AND kind = ?2 AND role = ?3 AND folder = ?4 AND name = ?5",
        (
            machine,
            kind_word(place.kind),
            role_word(place.role),
            place.folder,
            &place.name,
        ),
        |row| row.get(0),
    )
    .optional()
}

/// A seat from a Hello, cleaned: the host exactly 16 hex digits, the
/// account at most 32 characters. Anything else is no seat.
pub fn cleaned_seat(seat: &Seat) -> Option<Seat> {
    let host = seat.host.to_ascii_lowercase();
    if host.len() != 16 || !host.chars().all(|letter| letter.is_ascii_hexdigit()) {
        return None;
    }
    let account = clean(&seat.account, 32);
    if account.is_empty() {
        return None;
    }
    Some(Seat {
        host,
        account,
        rootless: seat.rootless,
    })
}

/// Keeps the seat a Hello carried (none: an older Ghostship).
pub fn store_seat(db: &Connection, machine: &str, seat: Option<&Seat>) -> rusqlite::Result<()> {
    let seat = seat.and_then(cleaned_seat);
    db.execute(
        "UPDATE machines SET seat_host = ?2, seat_account = ?3, seat_rootless = ?4 WHERE id = ?1",
        (
            machine,
            seat.as_ref().map(|seat| seat.host.clone()),
            seat.as_ref().map(|seat| seat.account.clone()),
            seat.as_ref().map(|seat| seat.rootless),
        ),
    )?;
    Ok(())
}

pub fn seat_of(db: &Connection, machine: &str) -> rusqlite::Result<Option<Seat>> {
    db.query_row(
        "SELECT seat_host, seat_account, seat_rootless FROM machines WHERE id = ?1",
        [machine],
        |row| {
            let host: Option<String> = row.get(0)?;
            let account: Option<String> = row.get(1)?;
            let rootless: Option<bool> = row.get(2)?;
            Ok(host.zip(account).map(|(host, account)| Seat {
                host,
                account,
                rootless: rootless.unwrap_or(false),
            }))
        },
    )
    .optional()
    .map(Option::flatten)
}

/// The machines on the host `host`: id, name and seat, by account.
pub fn same_host(db: &Connection, host: &str) -> rusqlite::Result<Vec<(String, String, Seat)>> {
    db.prepare(
        "SELECT id, name, seat_account, seat_rootless FROM machines
          WHERE seat_host = ?1 AND seat_account IS NOT NULL
          ORDER BY seat_account, name COLLATE NOCASE",
    )?
    .query_map([host], |row| {
        let rootless: Option<bool> = row.get(3)?;
        Ok((
            row.get(0)?,
            row.get(1)?,
            Seat {
                host: host.to_string(),
                account: row.get(2)?,
                rootless: rootless.unwrap_or(false),
            },
        ))
    })?
    .collect()
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
