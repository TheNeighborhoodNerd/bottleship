//! Code plugins (step 36, `s37`, `f32`): a plugin's `plugin.wasm`, run with
//! Extism in Wasmtime's WebAssembly sandbox.
//!
//! What keeps it in:
//! - No WASI, no HTTP, no files: Extism is built without them and every
//!   plugin is made with `with_wasi(false)`. A module that imports anything
//!   else fails to load.
//! - Its only way out is Bottleship's host functions below, and each one
//!   asks [`crate::capabilities::allowed`] first, with the plugin as holder:
//!   the same single check data plugins and program tokens go through.
//! - Every call has a time limit ([`CALL_SECONDS`]) and a memory limit
//!   ([`MEMORY_PAGES`]); answers and inputs are capped; a plugin runs at
//!   most [`AT_ONCE`] calls at a time, on helper threads, so a slow one
//!   never holds up pages.
//! - Each call gets a fresh instance: nothing is kept between calls except
//!   through collections it may write.
//! - It never reaches the agent: there is no host function for it, and no
//!   capability for it exists (`capabilities` tests that).
//! - Unsigned code (uploaded rather than from the signed library) runs only
//!   while "Allow unsigned code plugins" is on.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use extism::{
    CompiledPlugin, CurrentPlugin, Manifest, PTR, Plugin, PluginBuilder, UserData, Val, Wasm,
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use crate::access::Viewer;
use crate::capabilities::{Capability, Holder, OWN};
use crate::db::Db;

/// The longest one call may run.
pub const CALL_SECONDS: u64 = 2;
/// The most memory one call may use, in WebAssembly pages of 64 KiB: 32 MiB.
pub const MEMORY_PAGES: u32 = 512;
/// The longest answer a plugin may give, and the longest input a host
/// function reads from it.
pub const MAX_ANSWER_BYTES: usize = 256 * 1024;
/// Calls one plugin may run at once.
pub const AT_ONCE: usize = 4;
/// Calls all code plugins together may run at once.
pub const ALL_AT_ONCE: usize = 8;
/// Host function calls one call may make, and log lines it may write.
pub const HOST_CALLS: u32 = 64;
pub const LOG_CALLS: u32 = 10;
/// Fuel (roughly, WebAssembly instructions) for one call: a backstop behind
/// the time limit. Any start-up code gets far less.
pub const CALL_FUEL: u64 = 4_000_000_000;
pub const START_FUEL: u64 = 10_000_000;
/// The hard ceiling for each memory, set in the engine itself: memories
/// can't move, so they can never grow past this, not even before Extism's
/// own limit applies (review M2).
pub const MEMORY_CEILING_BYTES: u64 = 64 * 1024 * 1024;
/// The most table entries a module may declare, and tables it may have.
pub const MAX_TABLE: u64 = 10_000;
pub const MAX_TABLES: u32 = 2;
/// The longest log line read from a plugin's memory.
pub const MAX_LOG_READ: usize = 4096;
/// Exports that run as start-up code; a module with one, or with a start
/// section, is refused (review M2).
pub const START_EXPORTS: [&str; 5] = [
    "_start",
    "_initialize",
    "__wasm_call_ctors",
    "hs_init",
    "main",
];
/// Events waiting for one plugin; past this the oldest waiting are dropped
/// (and that is noted in its log).
pub const QUEUE: usize = 32;
/// Lines kept in each plugin's log.
pub const LOG_LINES: i64 = 50;
/// The longest log line.
pub const LOG_LINE_CHARS: usize = 500;
/// The setting that lets uploaded (unsigned) code plugins run.
pub const ALLOW_UNSIGNED: &str = "allow_unsigned_code";
/// How a plugin's changes are labelled in the activity log.
pub const LOG_LABEL: &str = "a code plugin";

/// Why a call didn't give an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// Not installed, switched off, unsigned while that isn't allowed, or
    /// without code.
    NotRunnable,
    /// It didn't load or failed while running (ran out of time or memory,
    /// or returned an error). The words are for the plugin's log.
    Failed(String),
    /// Its answer was bigger than [`MAX_ANSWER_BYTES`].
    TooBig,
    /// It already has [`AT_ONCE`] calls running.
    Busy,
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotRunnable => write!(
                f,
                "not running (switched off, or unsigned code not allowed)"
            ),
            Self::Failed(why) => write!(f, "{why}"),
            Self::TooBig => write!(f, "its answer was too big"),
            Self::Busy => write!(f, "busy"),
        }
    }
}

struct Loaded {
    fingerprint: [u8; 32],
    compiled: Arc<CompiledPlugin>,
}

/// Compiled plugins and their places to run, for the whole process, by data
/// folder and plugin key (a compiled plugin holds its database).
type Place = (std::path::PathBuf, String);
static LOADED: std::sync::LazyLock<Mutex<HashMap<Place, Loaded>>> =
    std::sync::LazyLock::new(Mutex::default);
static GATES: std::sync::LazyLock<Mutex<HashMap<Place, Arc<Semaphore>>>> =
    std::sync::LazyLock::new(Mutex::default);

/// Blocks drawn lately, kept [`BLOCK_SECONDS`] so a busy page doesn't call
/// the plugin on every view.
/// When a block was drawn, and its text (`None`: it failed).
type Drawn = (i64, Option<String>);
static DRAWN: std::sync::LazyLock<Mutex<HashMap<Place, Drawn>>> =
    std::sync::LazyLock::new(Mutex::default);
/// How long a drawn block is kept.
pub const BLOCK_SECONDS: i64 = 30;

/// Code that failed to compile, by place and fingerprint: not compiled
/// again until it changes.
/// The code's fingerprint, and why it didn't load.
type Failure = ([u8; 32], String);
static FAILED: std::sync::LazyLock<Mutex<HashMap<Place, Failure>>> =
    std::sync::LazyLock::new(Mutex::default);
/// One compile at a time for the whole process.
static COMPILING: std::sync::LazyLock<Arc<tokio::sync::Mutex<()>>> =
    std::sync::LazyLock::new(Arc::default);
/// A longer time limit for one data folder, set only by tests (#83).
static SLOWER: std::sync::LazyLock<Mutex<HashMap<std::path::PathBuf, u64>>> =
    std::sync::LazyLock::new(Mutex::default);

/// For tests only: calls of plugins under this data folder may run for
/// `seconds`, not [`CALL_SECONDS`], so a busy test machine doesn't fail a
/// call that should work (#83). Set before the plugin is installed.
/// Bottleship itself never calls it; every other folder keeps the real
/// limit.
pub fn allow_slower_calls_for_tests(data_dir: &std::path::Path, seconds: u64) {
    SLOWER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(data_dir.to_path_buf(), seconds);
}

/// The time limit for calls of plugins under this data folder.
fn call_seconds(data_dir: &std::path::Path) -> u64 {
    SLOWER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(data_dir)
        .copied()
        .unwrap_or(CALL_SECONDS)
}
/// Places for all code plugins' calls together.
static ALL: std::sync::LazyLock<Arc<Semaphore>> =
    std::sync::LazyLock::new(|| Arc::new(Semaphore::new(ALL_AT_ONCE)));
/// Bumped when a plugin's blocks are dropped, so a draw that started before
/// doesn't put old text back.
static GENERATION: std::sync::LazyLock<Mutex<HashMap<Place, u64>>> =
    std::sync::LazyLock::new(Mutex::default);

fn generation(place: &Place) -> u64 {
    *GENERATION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(place)
        .unwrap_or(&0)
}

/// Refuses a module that would run code of its own when loaded (a start
/// section or a start-up export), or that declares more memory or table than
/// a call may have. Read with wasmparser, the reader Wasmtime itself uses.
pub fn check_module(code: &[u8]) -> Result<(), String> {
    use wasmparser::{Parser, Payload, WasmFeatures};
    // Whole-module validation, without the newer proposals a plugin has no
    // use for (#143): garbage collection, tail calls, typed function
    // references and exceptions. Extism switches them on in Wasmtime for its
    // own kernel, so a plugin using them is refused here instead, before
    // Wasmtime ever compiles it.
    let mut features = WasmFeatures::default();
    features.remove(
        WasmFeatures::GC
            | WasmFeatures::TAIL_CALL
            | WasmFeatures::FUNCTION_REFERENCES
            | WasmFeatures::EXCEPTIONS
            | WasmFeatures::LEGACY_EXCEPTIONS
            | WasmFeatures::STACK_SWITCHING,
    );
    wasmparser::Validator::new_with_features(features)
        .validate_all(code)
        .map_err(|_| {
            "it isn't valid WebAssembly, or uses features Bottleship doesn't allow \
             (garbage collection, tail calls, typed function references or exceptions)"
                .to_string()
        })?;
    for payload in Parser::new(0).parse_all(code) {
        match payload
            .map_err(|_| "it isn't a WebAssembly module Bottleship can read".to_string())?
        {
            Payload::StartSection { .. } => {
                return Err("it runs code of its own when loaded".to_string());
            }
            Payload::ExportSection(exports) => {
                for export in exports {
                    let export = export.map_err(|_| "its exports can't be read".to_string())?;
                    if START_EXPORTS.contains(&export.name) {
                        return Err(format!(
                            "it runs code of its own when loaded ({})",
                            export.name
                        ));
                    }
                }
            }
            // Only Bottleship's and Extism's own functions may be imported:
            // no WASI, no memories, tables or globals, and never the module
            // itself (Extism would link it into itself for ever: a crash).
            Payload::ImportSection(imports) => {
                for import in imports.into_imports() {
                    let import = import.map_err(|_| "its imports can't be read".to_string())?;
                    let from_us = matches!(import.module, "extism:host/env" | "extism:host/user");
                    if !from_us || !matches!(import.ty, wasmparser::TypeRef::Func(_)) {
                        return Err(format!(
                            "it asks for something Bottleship doesn't give ({}.{})",
                            import.module.chars().take(40).collect::<String>(),
                            import.name.chars().take(40).collect::<String>()
                        ));
                    }
                }
            }
            Payload::MemorySection(memories) => {
                if memories.count() > 1 {
                    return Err("it has more than one memory".to_string());
                }
                for memory in memories {
                    let memory = memory.map_err(|_| "its memory can't be read".to_string())?;
                    if memory.memory64 || memory.shared || memory.initial > u64::from(MEMORY_PAGES)
                    {
                        return Err("it asks for more memory than a plugin may have".to_string());
                    }
                }
            }
            // Tables aren't counted in the memory limit, so each must say
            // how big it may grow, within the cap (review: table.grow).
            Payload::TableSection(tables) => {
                if tables.count() > MAX_TABLES {
                    return Err("it has too many tables".to_string());
                }
                for table in tables {
                    let table = table.map_err(|_| "its tables can't be read".to_string())?;
                    let capped = table.ty.maximum.is_some_and(|most| most <= MAX_TABLE);
                    if table.ty.table64 || table.ty.initial > MAX_TABLE || !capped {
                        return Err("its table may grow too big".to_string());
                    }
                }
            }
            Payload::ComponentSection { .. } | Payload::ModuleSection { .. } => {
                return Err("it isn't a plain WebAssembly module".to_string());
            }
            _ => {}
        }
    }
    Ok(())
}

/// Checks a plugin's code compiles in Bottleship's sandbox (at install, so
/// a broken one is refused there, not on every page view).
pub async fn check_compiles(db: Db, key: String, code: Vec<u8>) -> Result<(), String> {
    check_module(&code)?;
    let place = (db.data_dir().to_path_buf(), key.clone());
    let host = Host {
        db,
        key,
        handle: tokio::runtime::Handle::current(),
    };
    // The lock goes with the work, so a dropped request can't free it early.
    let one = Arc::clone(&COMPILING).lock_owned().await;
    tokio::task::spawn_blocking(move || {
        let _one = one;
        let fingerprint: [u8; 32] = Sha256::digest(&code).into();
        let compiled =
            compile(code, host, call_seconds(&place.0)).map_err(|error| error.to_string())?;
        // Linked once too: imports Bottleship doesn't give fail here.
        Plugin::new_from_compiled(&compiled).map_err(|error| {
            format!("it didn't load: {}", short(&error.root_cause().to_string()))
        })?;
        LOADED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                place,
                Loaded {
                    fingerprint,
                    compiled: Arc::new(compiled),
                },
            );
        Ok(())
    })
    .await
    .map_err(|_| "stopped while loading".to_string())?
}

/// Drops every drawn block kept for this data folder, and keeps ones being
/// drawn right now from being kept: a collection's visibility changed or it
/// was deleted (#143), so a block may now show rows a viewer can't see.
pub fn forget_drawn(folder: &std::path::Path) {
    let loaded: Vec<Place> = LOADED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .keys()
        .filter(|(their_folder, _)| their_folder == folder)
        .cloned()
        .collect();
    {
        let mut generation = GENERATION
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (place, count) in generation.iter_mut() {
            if place.0 == folder {
                *count += 1;
            }
        }
        for place in loaded {
            generation.entry(place).or_insert(1);
        }
    }
    DRAWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|(their_folder, _), _| their_folder != folder);
}

/// Drops a plugin's drawn blocks (after it handled an event).
fn forget_blocks(place: &Place) {
    *GENERATION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(place.clone())
        .or_insert(0) += 1;
    let (folder, key) = place;
    let prefix = [key.as_str(), "/"].concat();
    DRAWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|(their_folder, block), _| their_folder != folder || !block.starts_with(&prefix));
}

/// Runs code plugins. Cheap to make: what it compiles is kept for the
/// process.
#[derive(Clone)]
pub struct CodePlugins {
    db: Db,
}

impl std::fmt::Debug for CodePlugins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodePlugins").finish_non_exhaustive()
    }
}

/// Whether unsigned code plugins may run (the admin's setting).
pub fn unsigned_allowed(db: &Connection) -> rusqlite::Result<bool> {
    Ok(db
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [ALLOW_UNSIGNED],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .is_some_and(|value| value == "1"))
}

/// Turns "Allow unsigned code plugins" on or off.
pub fn set_unsigned_allowed(db: &Connection, on: bool) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
        (ALLOW_UNSIGNED, if on { "1" } else { "0" }),
    )?;
    Ok(())
}

/// How the setting is named in the activity log.
pub const SETTING_LOG_SUBJECT: &str = "Allow unsigned code plugins";

/// A plugin's code, if it may run now: installed, switched on, and signed
/// (or unsigned code allowed).
fn runnable_code(db: &Connection, key: &str) -> rusqlite::Result<Option<Vec<u8>>> {
    let unsigned_ok = unsigned_allowed(db)?;
    db.query_row(
        "SELECT f.data FROM plugin_files f JOIN plugins p ON p.key = f.plugin
          WHERE f.plugin = ?1 AND f.kind = 'code' AND p.enabled = 1
            AND (p.signed = 1 OR ?2)",
        (key, unsigned_ok),
        |row| row.get(0),
    )
    .optional()
}

/// Adds a line to a plugin's log, keeping the newest [`LOG_LINES`].
pub fn log_line(db: &Connection, key: &str, line: &str, now: i64) -> rusqlite::Result<()> {
    let line: String = line
        .chars()
        .filter(|c| !c.is_control())
        .take(LOG_LINE_CHARS)
        .collect();
    let exists: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM plugins WHERE key = ?1)",
        [key],
        |row| row.get(0),
    )?;
    if !exists {
        return Ok(());
    }
    db.execute(
        "INSERT INTO plugin_log (plugin, at, line) VALUES (?1, ?2, ?3)",
        (key, now, &line),
    )?;
    db.execute(
        "DELETE FROM plugin_log WHERE plugin = ?1 AND id NOT IN
           (SELECT id FROM plugin_log WHERE plugin = ?1 ORDER BY id DESC LIMIT ?2)",
        (key, LOG_LINES),
    )?;
    Ok(())
}

/// A plugin's log, newest first.
pub fn log_of(db: &Connection, key: &str) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare("SELECT at, line FROM plugin_log WHERE plugin = ?1 ORDER BY id DESC")?
        .query_map([key], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

impl CodePlugins {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    fn place(&self, key: &str) -> Place {
        (self.db.data_dir().to_path_buf(), key.to_string())
    }

    fn gate(&self, key: &str) -> Arc<Semaphore> {
        let mut gates = GATES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(
            gates
                .entry(self.place(key))
                .or_insert_with(|| Arc::new(Semaphore::new(AT_ONCE))),
        )
    }

    /// Notes a line in the plugin's log (problems are only printed).
    pub async fn note(&self, key: &str, line: String) {
        let key = key.to_string();
        let now = crate::web::now();
        if let Err(error) = self.db.call(move |db| log_line(db, &key, &line, now)).await {
            eprintln!("A code plugin's log couldn't be written: {error}");
        }
    }

    /// The plugin, compiled (once per version of its code).
    async fn compiled(&self, key: &str) -> Result<Arc<CompiledPlugin>, CallError> {
        let owned = key.to_string();
        let code = self
            .db
            .read(move |db| runnable_code(db, &owned))
            .await
            .map_err(|error| CallError::Failed(error.to_string()))?
            .ok_or(CallError::NotRunnable)?;
        let fingerprint: [u8; 32] = Sha256::digest(&code).into();
        let cached = || -> Option<Result<Arc<CompiledPlugin>, CallError>> {
            if let Some((failed, why)) = FAILED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&self.place(key))
                && *failed == fingerprint
            {
                return Some(Err(CallError::Failed(why.clone())));
            }
            let loaded = LOADED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            loaded
                .get(&self.place(key))
                .filter(|found| found.fingerprint == fingerprint)
                .map(|found| Ok(Arc::clone(&found.compiled)))
        };
        if let Some(ready) = cached() {
            return ready;
        }
        // One compile at a time; another caller may have done it meanwhile.
        // The lock goes with the work, so a dropped request can't free it.
        let one = Arc::clone(&COMPILING).lock_owned().await;
        if let Some(ready) = cached() {
            return ready;
        }
        if let Err(why) = check_module(&code) {
            let why = format!("it didn't load: {why}");
            FAILED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(self.place(key), (fingerprint, why.clone()));
            return Err(CallError::Failed(why));
        }
        let host = Host {
            db: self.db.clone(),
            key: key.to_string(),
            handle: tokio::runtime::Handle::current(),
        };
        let place = self.place(key);
        tokio::task::spawn_blocking(move || {
            let _one = one;
            match compile(code, host, call_seconds(&place.0)) {
                Ok(compiled) => {
                    let compiled = Arc::new(compiled);
                    LOADED
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(
                            place,
                            Loaded {
                                fingerprint,
                                compiled: Arc::clone(&compiled),
                            },
                        );
                    Ok(compiled)
                }
                Err(error) => {
                    FAILED
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(place, (fingerprint, error.to_string()));
                    Err(error)
                }
            }
        })
        .await
        .map_err(|_| CallError::Failed("stopped while loading".to_string()))?
    }

    /// Calls one of the plugin's exports with `input` (JSON), with all the
    /// limits. Failures are noted in the plugin's log.
    pub async fn call(
        &self,
        key: &str,
        export: &'static str,
        input: Value,
    ) -> Result<Vec<u8>, CallError> {
        self.call_as(key, export, input, None).await
    }

    /// [`CodePlugins::call`], for a viewer (a block on a page): the plugin
    /// then reads only collections that viewer may see.
    async fn call_as(
        &self,
        key: &str,
        export: &'static str,
        input: Value,
        viewer: Option<Viewer>,
    ) -> Result<Vec<u8>, CallError> {
        let gate = self.gate(key);
        let Ok(own) = gate.try_acquire_owned() else {
            return Err(CallError::Busy);
        };
        let Ok(shared) = Arc::clone(&ALL).try_acquire_owned() else {
            return Err(CallError::Busy);
        };
        let result = self
            .call_now(key, export, input, viewer, [own, shared])
            .await;
        if let Err(error) = &result
            && !matches!(error, CallError::NotRunnable | CallError::Busy)
        {
            self.note(key, format!("{export}: {error}")).await;
        }
        result
    }

    async fn call_now(
        &self,
        key: &str,
        export: &'static str,
        input: Value,
        viewer: Option<Viewer>,
        places: [tokio::sync::OwnedSemaphorePermit; 2],
    ) -> Result<Vec<u8>, CallError> {
        let compiled = self.compiled(key).await?;
        let input = input.to_string();
        tokio::task::spawn_blocking(move || {
            // The places to run go with the work: a request that is dropped
            // meanwhile doesn't free them while the call still runs.
            let _places = places;
            // Imports Bottleship doesn't give (WASI, say) fail here.
            let mut plugin = Plugin::new_from_compiled(&compiled).map_err(|error| {
                CallError::Failed(format!(
                    "it didn't load: {}",
                    short(&error.root_cause().to_string())
                ))
            })?;
            if !plugin.function_exists(export) {
                return Err(CallError::Failed(format!("it has no {export}")));
            }
            let context = CallContext {
                viewer,
                host_calls: 0,
                log_calls: 0,
            };
            let answer: Vec<u8> = plugin
                .call_with_host_context::<&str, &[u8], CallContext>(export, &input, context)
                .map(<[u8]>::to_vec)
                .map_err(|error| {
                    CallError::Failed(plain(&short(&error.root_cause().to_string())))
                })?;
            if answer.len() > MAX_ANSWER_BYTES {
                return Err(CallError::TooBig);
            }
            Ok(answer)
        })
        .await
        .map_err(|_| CallError::Failed("stopped while running".to_string()))?
    }

    /// Asks the plugin to draw one of its blocks for `viewer`: page text
    /// (the same simple format and cleaning as pages), never HTML. While
    /// drawing, it reads only collections the viewer may see; the text is
    /// kept [`BLOCK_SECONDS`] per kind of viewer, and so is a failure.
    pub async fn draw_block(
        &self,
        key: &str,
        block: &str,
        viewer: &Viewer,
    ) -> Result<String, CallError> {
        let allowed = crate::capabilities::check(
            &self.db,
            Holder::Plugin(key.to_string()),
            Capability::DrawBlocks,
            String::new(),
        )
        .await
        .unwrap_or(false);
        let listed = self.lists_block(key, block).await;
        let owned = key.to_string();
        let runnable = self
            .db
            .read(move |db| runnable_code(db, &owned).map(|code| code.is_some()))
            .await
            .unwrap_or(false);
        if !allowed || !listed || !runnable {
            return Err(CallError::NotRunnable);
        }
        let place = (
            self.db.data_dir().to_path_buf(),
            [key, "/", block, "/", &viewer_class(viewer)].concat(),
        );
        let now = crate::web::now();
        if let Some((at, text)) = DRAWN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&place)
            && now - at < BLOCK_SECONDS
        {
            return text.clone().ok_or(CallError::Busy);
        }
        // Drawn and kept in a task of its own, so a visitor who leaves
        // doesn't stop the text being kept (and drawn again on every view).
        let (code, key, block, viewer) = (
            self.clone(),
            key.to_string(),
            block.to_string(),
            viewer.clone(),
        );
        tokio::spawn(async move {
            let started = generation(&code.place(&key));
            let signed_in = !matches!(viewer, Viewer::Anonymous);
            let drawn = code
                .call_as(
                    &key,
                    "draw_block",
                    json!({ "block": block, "signed_in": signed_in }),
                    Some(viewer),
                )
                .await
                .and_then(|answer| {
                    String::from_utf8(answer)
                        .map_err(|_| CallError::Failed("its block wasn't text".to_string()))
                });
            // Kept unless its blocks were dropped meanwhile (an event changed
            // them); a failure is kept too, so it isn't retried on every view,
            // but not "busy", which passes.
            if generation(&code.place(&key)) == started && drawn != Err(CallError::Busy) {
                DRAWN
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(place, (now, drawn.as_ref().ok().cloned()));
            }
            drawn
        })
        .await
        .map_err(|_| CallError::Failed("stopped while drawing".to_string()))?
    }

    async fn lists_block(&self, key: &str, block: &str) -> bool {
        let key = key.to_string();
        let manifest = self
            .db
            .read(move |db| {
                db.query_row(
                    "SELECT manifest FROM plugins WHERE key = ?1",
                    [&key],
                    |row| row.get::<_, String>(0),
                )
                .optional()
            })
            .await
            .ok()
            .flatten();
        manifest
            .and_then(|json| crate::plugins::read_manifest(&json).ok())
            .and_then(|manifest| manifest.code)
            .is_some_and(|code| code.blocks.iter().any(|listed| listed == block))
    }

    /// Code plugins that may hear this kind of event now.
    async fn hearing(&self, kind: crate::events::EventKind) -> Vec<String> {
        if crate::plugins::PRIVATE_EVENTS.contains(&kind) {
            return Vec::new();
        }
        let kind = kind.grant_key();
        self.db
            .read(move |db| {
                db.prepare(
                    "SELECT p.key FROM plugins p
                       JOIN capability_grants g ON g.holder_kind = 'plugin' AND g.holder = p.key
                      WHERE p.enabled = 1 AND g.capability = 'hear_events' AND g.target = ?1
                        AND EXISTS (SELECT 1 FROM plugin_files f WHERE f.plugin = p.key AND f.kind = 'code')",
                )?
                .query_map([kind], |row| row.get(0))?
                .collect()
            })
            .await
            .unwrap_or_default()
    }
}

/// Which viewers see the same block: by who may see what.
fn viewer_class(viewer: &Viewer) -> String {
    match viewer {
        Viewer::Anonymous => "anyone".to_string(),
        Viewer::Admin => "admin".to_string(),
        Viewer::Member { rank, groups } => {
            let mut groups: Vec<i64> = groups.iter().map(|group| group.get()).collect();
            groups.sort_unstable();
            format!("{rank:?}:{groups:?}")
        }
    }
}

/// Error words short enough for a log line.
/// The runtime's words for the two limits, said so an owner understands them
/// in the plugin's log (#47); anything else is kept as it is.
fn plain(why: &str) -> String {
    match why {
        "plugin ran out of fuel" => format!(
            "stopped: it did too much work in one call (the work limit, {} million steps)",
            CALL_FUEL / 1_000_000
        ),
        "timeout" => format!("stopped: it ran longer than {CALL_SECONDS} seconds"),
        other => other.to_string(),
    }
}

fn short(text: &str) -> String {
    text.lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(200)
        .collect()
}

/// Builds the sandbox for one plugin's code: no WASI, no cache on disk (the
/// container's files are read-only), the limits, and the host functions.
fn compile(code: Vec<u8>, host: Host, seconds: u64) -> Result<CompiledPlugin, CallError> {
    let mut manifest = Manifest::new([Wasm::data(code)])
        .with_timeout(Duration::from_secs(seconds))
        .with_memory_max(MEMORY_PAGES);
    // No plugin variables (kept between calls inside Extism): plugins keep
    // things in collections.
    manifest.memory.max_var_bytes = Some(0);
    let data = UserData::new(host);
    let mut engine = wasmtime::Config::new();
    engine
        .parallel_compilation(false)
        .memory_reservation(MEMORY_CEILING_BYTES)
        .memory_reservation_for_growth(0)
        .memory_may_move(false)
        .max_wasm_stack(512 * 1024);
    let builder = PluginBuilder::new(manifest)
        .with_wasi(false)
        .with_cache_disabled()
        .with_wasmtime_config(engine)
        .with_fuel_limit(CALL_FUEL)
        .with_initialization_fuel_limit(START_FUEL)
        .with_function(
            "bottleship_read_rows",
            [PTR],
            [PTR],
            data.clone(),
            read_rows,
        )
        .with_function("bottleship_add_row", [PTR], [PTR], data.clone(), add_row)
        .with_function("bottleship_log", [PTR], [], data, log);
    builder.compile().map_err(|error| {
        CallError::Failed(format!(
            "it didn't load: {}",
            short(&error.root_cause().to_string())
        ))
    })
}

/// What host functions need: the database, the plugin they run for, and a
/// way back into Bottleship's async code (they run on helper threads).
#[derive(Clone)]
struct Host {
    db: Db,
    key: String,
    handle: tokio::runtime::Handle,
}

impl Host {
    fn holder(&self) -> Holder {
        Holder::Plugin(self.key.clone())
    }

    /// The collection by its address name, if this plugin may use it this
    /// way: granted by name, or granted "own" and made from its own shape.
    fn collection(
        &self,
        slug: &str,
        capability: Capability,
        viewer: Option<&Viewer>,
    ) -> Result<crate::collections::Collection, String> {
        let collections = crate::collections::Collections::new(self.db.clone());
        let found = self
            .handle
            .block_on(collections.by_slug(slug))
            .map_err(|_| "try again later".to_string())?;
        let Some(collection) = found else {
            return Err(refused(capability, slug));
        };
        let own = collection
            .shape
            .as_ref()
            .is_some_and(|(plugin, _)| *plugin == self.key);
        // While drawing for a viewer: only what that viewer may see.
        if viewer.is_some_and(|viewer| !collection.visible_to(viewer)) {
            return Err(refused(capability, &collection.slug));
        }
        let holder = self.holder();
        let slug = slug.to_string();
        let allowed = self
            .handle
            .block_on(self.db.read(move |db| {
                // A collection whose address happens to be "own" never
                // matches an "own" grant by name (review S2).
                let by_name =
                    slug != OWN && crate::capabilities::allowed(db, &holder, capability, &slug)?;
                Ok::<bool, rusqlite::Error>(
                    by_name || (own && crate::capabilities::allowed(db, &holder, capability, OWN)?),
                )
            }))
            .unwrap_or(false);
        if allowed {
            Ok(collection)
        } else {
            Err(refused(capability, &collection.slug))
        }
    }

    fn note(&self, line: String) {
        let key = self.key.clone();
        let now = crate::web::now();
        let _ = self
            .handle
            .block_on(self.db.call(move |db| log_line(db, &key, &line, now)));
    }

    fn read_rows(&self, input: &Value, viewer: Option<&Viewer>) -> Value {
        let slug = input
            .get("collection")
            .and_then(Value::as_str)
            .unwrap_or("");
        match self.collection(slug, Capability::ReadCollection, viewer) {
            Err(why) => {
                self.note(why.clone());
                json!({ "error": why })
            }
            Ok(collection) => {
                let collections = crate::collections::Collections::new(self.db.clone());
                match self.handle.block_on(collections.rows(collection.id)) {
                    Err(_) => json!({ "error": "try again later" }),
                    Ok(rows) => json!({
                        "rows": rows.iter().map(|row| json!({ "id": row.id.get(), "values": row.values })).collect::<Vec<_>>()
                    }),
                }
            }
        }
    }

    fn add_row(&self, input: &Value) -> Value {
        let slug = input
            .get("collection")
            .and_then(Value::as_str)
            .unwrap_or("");
        let collection = match self.collection(slug, Capability::WriteCollection, None) {
            Ok(collection) => collection,
            Err(why) => {
                self.note(why.clone());
                return json!({ "error": why });
            }
        };
        let Some(values) = input.get("values").and_then(Value::as_object) else {
            return json!({ "error": "values missing" });
        };
        let mut typed = Vec::with_capacity(values.len());
        for (key, value) in values {
            if collection.field(key).is_none() {
                return json!({ "error": format!("no field {key}") });
            }
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                Value::Null => String::new(),
                _ => return json!({ "error": format!("{key} isn't text or a number") }),
            };
            typed.push((key.clone(), text));
        }
        // A plugin's change is the Admin's, labelled as the plugin's.
        let owner: Option<i64> = self
            .handle
            .block_on(self.db.read(|db| {
                db.query_row(
                    "SELECT id FROM accounts WHERE owner = 1 ORDER BY id LIMIT 1",
                    [],
                    |row| row.get(0),
                )
                .optional()
            }))
            .ok()
            .flatten();
        let Some(owner) = owner else {
            return json!({ "error": "try again later" });
        };
        let who = crate::collections::Changer {
            account: crate::auth::AccountId::new(owner),
            from: std::net::IpAddr::from([127, 0, 0, 1]),
            via: Some(LOG_LABEL),
        };
        let collections = crate::collections::Collections::new(self.db.clone());
        match self.handle.block_on(collections.add_row(
            who,
            &collection,
            typed,
            false,
            crate::web::now(),
        )) {
            Err(_) => json!({ "error": "try again later" }),
            Ok(Err(why)) => json!({ "error": crate::tokens::collection_refusal(&why) }),
            Ok(Ok(row)) => json!({ "id": row.get() }),
        }
    }
}

fn refused(capability: Capability, target: &str) -> String {
    format!("refused: no permission to {} {target}", capability.key())
}

/// Reads a host function's input (JSON, capped) from the plugin's memory.
fn input_of(plugin: &mut CurrentPlugin, inputs: &[Val]) -> Result<Value, extism::Error> {
    let Some(first) = inputs.first() else {
        return Ok(Value::Null);
    };
    let bytes: &[u8] = plugin.memory_get_val(first)?;
    if bytes.len() > MAX_ANSWER_BYTES {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_slice(bytes).unwrap_or(Value::Null))
}

fn host_of(data: &UserData<Host>) -> Result<Host, extism::Error> {
    let shared = data.get()?;
    let host = shared
        .lock()
        .map_err(|_| extism::Error::msg("host data unavailable"))?
        .clone();
    Ok(host)
}

fn answer_with(
    plugin: &mut CurrentPlugin,
    outputs: &mut [Val],
    answer: &Value,
) -> Result<(), extism::Error> {
    if let Some(first) = outputs.first_mut() {
        plugin.memory_set_val(first, answer.to_string())?;
    }
    Ok(())
}

/// The call's own context: who a block is drawn for, and what it has used
/// of its host-call budget.
struct CallContext {
    viewer: Option<Viewer>,
    host_calls: u32,
    log_calls: u32,
}

/// Counts a host call against the call's budget; the viewer, if any.
fn spend(plugin: &mut CurrentPlugin, logging: bool) -> Result<Option<Viewer>, extism::Error> {
    let context = plugin.host_context::<CallContext>()?;
    context.host_calls += 1;
    if logging {
        context.log_calls += 1;
    }
    if context.host_calls > HOST_CALLS || context.log_calls > LOG_CALLS {
        return Err(extism::Error::msg(
            "too many calls to Bottleship in one call",
        ));
    }
    Ok(context.viewer.clone())
}

fn read_rows(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    data: UserData<Host>,
) -> Result<(), extism::Error> {
    let viewer = spend(plugin, false)?;
    let input = input_of(plugin, inputs)?;
    let answer = host_of(&data)?.read_rows(&input, viewer.as_ref());
    answer_with(plugin, outputs, &answer)
}

fn add_row(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    data: UserData<Host>,
) -> Result<(), extism::Error> {
    // Nothing is written while a block is drawn for a page's visitor.
    if spend(plugin, false)?.is_some() {
        let answer = json!({ "error": "refused: no changes while drawing a block" });
        return answer_with(plugin, outputs, &answer);
    }
    let input = input_of(plugin, inputs)?;
    let answer = host_of(&data)?.add_row(&input);
    answer_with(plugin, outputs, &answer)
}

fn log(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    _outputs: &mut [Val],
    data: UserData<Host>,
) -> Result<(), extism::Error> {
    spend(plugin, true)?;
    let Some(first) = inputs.first() else {
        return Ok(());
    };
    let bytes: &[u8] = plugin.memory_get_val(first).unwrap_or_default();
    let text = String::from_utf8_lossy(bytes.get(..MAX_LOG_READ).unwrap_or(bytes)).into_owned();
    host_of(&data)?.note(text);
    Ok(())
}

/// Tells code plugins about events they may hear, each plugin's in turn:
/// at most [`QUEUE`] waiting per plugin; past that, new ones are dropped
/// (and that is noted in its log).
pub async fn keep_telling(code: CodePlugins, events: crate::events::Events) {
    let mut heard = events.subscribe_all();
    let waiting: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
    loop {
        let event = match heard.recv().await {
            Ok(event) => event,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(missed)) => {
                eprintln!("Code plugins missed {missed} events (too many at once).");
                continue;
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
        };
        for key in code.hearing(event.kind).await {
            let queued = {
                let mut counts = waiting
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let count = counts.entry(key.clone()).or_insert(0);
                if *count >= QUEUE {
                    None
                } else {
                    *count += 1;
                    Some(())
                }
            };
            if queued.is_none() {
                code.note(
                    &key,
                    format!("too many events waiting: {} dropped", event.kind.key()),
                )
                .await;
                continue;
            }
            let (code, waiting, event) = (code.clone(), Arc::clone(&waiting), event.clone());
            tokio::spawn(async move {
                // Each plugin's events wait their turn for a place to run.
                let gate = code.gate(&key);
                if let Ok(own) = gate.acquire_owned().await
                    && let Ok(shared) = Arc::clone(&ALL).acquire_owned().await
                {
                    let input = json!({ "kind": event.kind.key(), "subject": event.subject, "at": event.at });
                    match code
                        .call_now(&key, "on_event", input, None, [own, shared])
                        .await
                    {
                        // It probably changed what its blocks show.
                        Ok(_) => forget_blocks(&code.place(&key)),
                        Err(CallError::NotRunnable) => {}
                        Err(error) => code.note(&key, format!("on_event: {error}")).await,
                    }
                }
                if let Some(count) = waiting
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get_mut(&key)
                {
                    *count = count.saturating_sub(1);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    /// #143: a collection's visibility changing drops that data folder's
    /// drawn blocks (and keeps one being drawn from being kept), never
    /// another folder's.
    #[test]
    fn a_visibility_change_drops_the_folders_drawn_blocks() {
        let here = std::path::PathBuf::from("/forget-drawn-test/here");
        let there = std::path::PathBuf::from("/forget-drawn-test/there");
        let block = |folder: &std::path::PathBuf| (folder.clone(), "notes/today/admin".to_string());
        let plugin = (here.clone(), "notes".to_string());
        {
            let mut drawn = DRAWN.lock().unwrap();
            drawn.insert(block(&here), (1, Some("rows".to_string())));
            drawn.insert(block(&there), (1, Some("rows".to_string())));
        }
        GENERATION.lock().unwrap().insert(plugin.clone(), 3);
        forget_drawn(&here);
        let drawn = DRAWN.lock().unwrap();
        assert!(!drawn.contains_key(&block(&here)));
        assert!(drawn.contains_key(&block(&there)), "another folder's stays");
        drop(drawn);
        assert_eq!(generation(&plugin), 4, "a block being drawn isn't kept");
        DRAWN.lock().unwrap().remove(&block(&there));
    }

    #[test]
    fn a_module_using_tail_calls_is_refused() {
        // One function, `() -> ()`, whose body is `return_call 0`.
        let mut wasm = b"\0asm\x01\0\0\0".to_vec();
        wasm.extend([0x01, 0x04, 0x01, 0x60, 0x00, 0x00]);
        wasm.extend([0x03, 0x02, 0x01, 0x00]);
        wasm.extend([0x0a, 0x06, 0x01, 0x04, 0x00, 0x12, 0x00, 0x0b]);
        let why = check_module(&wasm).unwrap_err();
        assert!(why.contains("tail calls"), "{why}");
    }

    #[test]
    fn the_limits_are_said_in_plain_words() {
        assert_eq!(
            plain("plugin ran out of fuel"),
            "stopped: it did too much work in one call (the work limit, 4000 million steps)"
        );
        assert_eq!(plain("timeout"), "stopped: it ran longer than 2 seconds");
        assert_eq!(plain("it has no draw_block"), "it has no draw_block");
    }
}
