//! Code plugins (step 36): the sandbox, its limits, the capability check on
//! every host call, unsigned code, and page blocks. The test plugins are
//! built from `tests/plugins/` by `scripts/test-plugins.sh`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use bottleship::auth::{AdminSession, Auth, LoginOutcome, SecretKey, Session};
use bottleship::codeplugins::{CallError, CodePlugins};
use bottleship::collections::Collections;
use bottleship::config::Config;
use bottleship::db::Db;
use serde_json::json;

const FRIENDLY: &[u8] = include_bytes!("data/plugins/friendly.wasm");
const HOSTILE: &[u8] = include_bytes!("data/plugins/hostile.wasm");
const PASSWORD: &str = "correct horse battery";
const SHAPE: &str = r#"{"name": "Guestbook", "fields": [{"key": "name", "label": "Name", "kind": "text"}],
  "block": {"list": {"fields": ["name"]}}}"#;

/// The tests that run plugins take turns. A hostile plugin keeps a core busy
/// until its limit stops it, and on a small CI runner that slowed a friendly
/// call in another test past the 2-second time limit, which is wall-clock
/// time, not work done.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Site {
    _turn: tokio::sync::MutexGuard<'static, ()>,
    _folder: tempfile::TempDir,
    db: Db,
    auth: Auth,
    admin: AdminSession,
}

async fn site() -> Site {
    let turn = TURN.lock().await;
    let folder = tempfile::tempdir().unwrap();
    let config = Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    auth.create_first_admin("Sam", PASSWORD, 1).await.unwrap();
    let from = "192.168.1.20".parse().unwrap();
    let LoginOutcome::LoggedIn(done) = auth.start_login("Sam", PASSWORD, from, 2).await.unwrap()
    else {
        panic!("expected to be signed in");
    };
    let Session::Admin(admin) = done.session else {
        panic!("expected an admin");
    };
    Site {
        _turn: turn,
        _folder: folder,
        db,
        auth,
        admin,
    }
}

fn manifest(key: &str, code: serde_json::Value) -> Vec<u8> {
    json!({ "format": 1, "interface": 1, "key": key, "name": key, "version": "1.0.0", "code": code })
        .to_string()
        .into_bytes()
}

impl Site {
    /// Installs a code plugin, switched on; `signed` as if from the library.
    async fn install(
        &self,
        key: &str,
        code: serde_json::Value,
        wasm: &[u8],
        shape: bool,
        signed: bool,
    ) {
        let mut files = vec![
            ("plugin.json".to_string(), manifest(key, code)),
            ("plugin.wasm".to_string(), wasm.to_vec()),
        ];
        if shape {
            files.push((
                "collections/guestbook.json".to_string(),
                SHAPE.as_bytes().to_vec(),
            ));
        }
        let installed = self.auth.install_plugin_files(files, 3).await.unwrap();
        assert_eq!(
            installed.as_deref(),
            Some(key),
            "the plugin should pass its checks"
        );
        let key = key.to_string();
        self.db
            .call(move |db| {
                db.execute(
                    "UPDATE plugins SET enabled = 1, signed = ?1 WHERE key = ?2",
                    (signed, &key),
                )
            })
            .await
            .unwrap();
    }

    async fn collection(&self, name: &str, shape_of: Option<&str>) {
        let collections = Collections::new(self.db.clone());
        let shape = match shape_of {
            Some(plugin) => {
                let shapes = self.auth.plugin_shapes().await.unwrap();
                let (from, key, shape) = shapes
                    .into_iter()
                    .find(|(from, _, _)| from == plugin)
                    .unwrap();
                Some((from, key, shape))
            }
            None => None,
        };
        let made = collections
            .create(&self.admin, name, shape, "192.168.1.20".parse().unwrap(), 4)
            .await
            .unwrap();
        assert!(made.is_ok(), "{made:?}");
    }

    async fn rows(&self, slug: &str) -> Vec<String> {
        let collections = Collections::new(self.db.clone());
        let (_, rows) = collections.with_rows(slug).await.unwrap().unwrap();
        rows.iter()
            .map(|row| {
                row.values
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string()
            })
            .collect()
    }

    async fn allow_unsigned(&self, on: bool) {
        self.db
            .call(move |db| bottleship::codeplugins::set_unsigned_allowed(db, on))
            .await
            .unwrap();
    }
}

fn friendly_code() -> serde_json::Value {
    json!({ "hears": ["member_joined"], "blocks": ["latest"],
            "asks": [{ "capability": "write_collection", "target": "own" }] })
}

#[tokio::test]
async fn a_friendly_plugin_hears_writes_its_own_collection_and_draws() {
    let site = site().await;
    site.install("friendly", friendly_code(), FRIENDLY, true, true)
        .await;
    site.collection("Guestbook", Some("friendly")).await;
    let code = CodePlugins::new(site.db.clone());

    let answer = code
        .call(
            "friendly",
            "on_event",
            json!({ "kind": "member_joined", "subject": "Robin", "at": 5 }),
        )
        .await
        .unwrap();
    assert!(
        String::from_utf8_lossy(&answer).contains("\"id\""),
        "{}",
        String::from_utf8_lossy(&answer)
    );
    assert_eq!(site.rows("guestbook").await, vec!["Robin"]);

    // An admin sees the guestbook's rows; an anonymous visitor doesn't,
    // as the collection isn't open to everyone (review S1): while drawing
    // for a viewer, the plugin reads only what that viewer may see.
    let drawn = code
        .draw_block("friendly", "latest", &bottleship::access::Viewer::Admin)
        .await
        .unwrap();
    assert!(
        drawn.contains("## Guestbook (latest)") && drawn.contains("- Robin"),
        "{drawn}"
    );
    let anyone = code
        .draw_block("friendly", "latest", &bottleship::access::Viewer::Anonymous)
        .await
        .unwrap();
    assert!(!anyone.contains("Robin"), "{anyone}");
    // A block it doesn't list isn't drawn.
    assert_eq!(
        code.draw_block("friendly", "other", &bottleship::access::Viewer::Anonymous)
            .await,
        Err(CallError::NotRunnable)
    );
    // Its log has its own line.
    let log = site
        .db
        .read(|db| bottleship::codeplugins::log_of(db, "friendly"))
        .await
        .unwrap();
    assert!(
        log.iter().any(|(_, line)| line.starts_with("added Robin")),
        "{log:?}"
    );
}

#[tokio::test]
async fn a_hostile_plugin_is_stopped_by_every_limit() {
    let site = site().await;
    // It may only read its own collections, and draw one block.
    site.install(
        "hostile",
        json!({ "blocks": ["evil"] }),
        HOSTILE,
        false,
        true,
    )
    .await;
    site.collection("Secrets", None).await;
    let code = CodePlugins::new(site.db.clone());

    // Compiled first (single-threaded, slow in a debug build), so the
    // clock below measures only the call.
    assert_eq!(
        code.call("hostile", "huge", json!({})).await,
        Err(CallError::TooBig)
    );
    // Running for ever: stopped at the time limit.
    let started = Instant::now();
    let spun = code.call("hostile", "spin", json!({})).await;
    assert!(matches!(spun, Err(CallError::Failed(_))), "{spun:?}");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );

    // Taking memory: stopped at 32 MB.
    let grew = code.call("hostile", "grow", json!({})).await;
    assert!(matches!(grew, Err(CallError::Failed(_))), "{grew:?}");

    // Answering with too much.
    assert_eq!(
        code.call("hostile", "huge", json!({})).await,
        Err(CallError::TooBig)
    );

    // A collection it was never given: refused both ways, nothing written.
    let sneaked = code.call("hostile", "sneak", json!({})).await.unwrap();
    let sneaked = String::from_utf8_lossy(&sneaked);
    assert_eq!(sneaked.matches("refused").count(), 2, "{sneaked}");
    assert!(site.rows("secrets").await.is_empty());

    // Its block's text is drawn like page text: no script, no javascript:
    // link, no forms or other blocks inside.
    let drawn = code
        .draw_block("hostile", "evil", &bottleship::access::Viewer::Anonymous)
        .await
        .unwrap();
    let page = bottleship::web::pages::site_pages::draw_message(&drawn).into_string();
    assert!(!page.contains("<script"), "{page}");
    assert!(!page.contains("href=\"javascript"), "{page}");
    assert!(!page.contains("<form"), "{page}");

    // Each failure is in its log.
    let log = site
        .db
        .read(|db| bottleship::codeplugins::log_of(db, "hostile"))
        .await
        .unwrap();
    assert!(log.len() >= 3, "{log:?}");
}

#[tokio::test]
async fn a_program_asking_for_files_or_the_network_doesnt_load() {
    let site = site().await;
    // A module importing WASI's fd_write (files and the console): there is no
    // WASI, so it can't load.
    let mut wasm = b"\0asm\x01\0\0\0".to_vec();
    wasm.extend([
        0x01, 0x09, 0x01, 0x60, 0x04, 0x7f, 0x7f, 0x7f, 0x7f, 0x01, 0x7f,
    ]);
    let module = b"wasi_snapshot_preview1";
    let field = b"fd_write";
    let mut imports = vec![0x01, u8::try_from(module.len()).unwrap()];
    imports.extend(module);
    imports.push(u8::try_from(field.len()).unwrap());
    imports.extend(field);
    imports.extend([0x00, 0x00]);
    wasm.push(0x02);
    wasm.push(u8::try_from(imports.len()).unwrap());
    wasm.extend(imports);
    // Refused when uploaded, before it could ever be installed or run.
    let manifest = manifest("files", json!({ "blocks": ["any"] }));
    let read =
        bottleship::plugins::read_files(&[("plugin.json", &manifest), ("plugin.wasm", &wasm)]);
    match read {
        Err(bottleship::plugins::PluginRefused::CodeUnsafe(why)) => {
            assert!(why.contains("wasi_snapshot_preview1"), "{why}");
        }
        other => panic!("expected it to be refused, got {other:?}"),
    }
    drop(site);
}

#[tokio::test]
async fn unsigned_code_runs_only_while_allowed_and_off_plugins_never() {
    let site = site().await;
    // A call that should work isn't failed by a busy CI machine (#83).
    bottleship::codeplugins::allow_slower_calls_for_tests(site.db.data_dir(), 30);
    site.install("friendly", friendly_code(), FRIENDLY, true, false)
        .await;
    site.collection("Guestbook", Some("friendly")).await;
    let code = CodePlugins::new(site.db.clone());
    let event = json!({ "kind": "member_joined", "subject": "Lee", "at": 5 });

    assert_eq!(
        code.call("friendly", "on_event", event.clone()).await,
        Err(CallError::NotRunnable)
    );
    site.allow_unsigned(true).await;
    // Says why when it fails (#83: it failed once in CI under load).
    let called = code.call("friendly", "on_event", event.clone()).await;
    assert!(called.is_ok(), "{called:?}");
    site.allow_unsigned(false).await;
    assert_eq!(
        code.call("friendly", "on_event", event.clone()).await,
        Err(CallError::NotRunnable)
    );

    // Signed, but switched off: never runs.
    site.db
        .call(|db| {
            db.execute(
                "UPDATE plugins SET signed = 1, enabled = 0 WHERE key = 'friendly'",
                [],
            )
        })
        .await
        .unwrap();
    assert_eq!(
        code.call("friendly", "on_event", event).await,
        Err(CallError::NotRunnable)
    );
    assert_eq!(site.rows("guestbook").await, vec!["Lee"]);
}

#[test]
fn the_code_section_is_checked() {
    let read = |code: serde_json::Value, with_wasm: bool| {
        let manifest = manifest("x", code);
        let mut files: Vec<(&str, &[u8])> = vec![("plugin.json", &manifest)];
        if with_wasm {
            files.push(("plugin.wasm", FRIENDLY));
        }
        bottleship::plugins::read_files(&files)
    };
    use bottleship::plugins::PluginRefused;
    assert!(read(json!({ "hears": ["member_joined"] }), true).is_ok());
    assert_eq!(
        read(json!({}), false).unwrap_err(),
        PluginRefused::SectionWithoutCode
    );
    assert!(matches!(
        read(json!({ "hears": ["reboot_server"] }), true),
        Err(PluginRefused::CodeSectionBad(_))
    ));
    // Only reading and adding rows may be asked for.
    assert!(matches!(
        read(
            json!({ "asks": [{ "capability": "manage_app_accounts", "target": "own" }] }),
            true
        ),
        Err(PluginRefused::CodeSectionBad(_))
    ));
    assert!(matches!(
        read(json!({ "unknown": true }), true),
        Err(PluginRefused::ManifestNotUnderstood)
    ));
    let no_section = br#"{"format":1,"interface":1,"key":"x","name":"x","version":"1.0.0"}"#;
    assert_eq!(
        bottleship::plugins::read_files(&[("plugin.json", no_section), ("plugin.wasm", FRIENDLY)])
            .unwrap_err(),
        PluginRefused::CodeWithoutSection
    );
    assert_eq!(
        bottleship::plugins::read_files(&[
            ("plugin.json", &manifest("x", json!({}))),
            ("plugin.wasm", b"MZ not wasm")
        ])
        .unwrap_err(),
        PluginRefused::CodeNotWasm
    );
}

/// A WebAssembly module of one empty function, with a start section or an
/// export of that function under `export` (review M2).
fn starting_module(start_section: bool, export: Option<&str>) -> Vec<u8> {
    let mut wasm = b"\0asm\x01\0\0\0".to_vec();
    wasm.extend([0x01, 0x04, 0x01, 0x60, 0x00, 0x00]); // type: () -> ()
    wasm.extend([0x03, 0x02, 0x01, 0x00]); // one function of that type
    if let Some(name) = export {
        let mut body = vec![0x01, u8::try_from(name.len()).unwrap()];
        body.extend(name.as_bytes());
        body.extend([0x00, 0x00]);
        wasm.push(0x07);
        wasm.push(u8::try_from(body.len()).unwrap());
        wasm.extend(body);
    }
    if start_section {
        wasm.extend([0x08, 0x01, 0x00]);
    }
    wasm.extend([0x0a, 0x04, 0x01, 0x02, 0x00, 0x0b]); // its body: end
    wasm
}

#[test]
fn programs_that_run_code_when_loaded_are_refused() {
    use bottleship::plugins::PluginRefused;
    let manifest = manifest("x", json!({ "blocks": ["b"] }));
    for (start, export) in [
        (true, None),
        (false, Some("_initialize")),
        (false, Some("__wasm_call_ctors")),
        (false, Some("_start")),
    ] {
        let wasm = starting_module(start, export);
        let read =
            bottleship::plugins::read_files(&[("plugin.json", &manifest), ("plugin.wasm", &wasm)]);
        assert!(
            matches!(read, Err(PluginRefused::CodeUnsafe(_))),
            "{start} {export:?}: {read:?}"
        );
    }
    // The same module without either is fine.
    let plain = starting_module(false, Some("draw_block"));
    assert!(
        bottleship::plugins::read_files(&[("plugin.json", &manifest), ("plugin.wasm", &plain)])
            .is_ok()
    );
}

#[test]
fn code_plugins_cant_hear_private_events() {
    use bottleship::plugins::PluginRefused;
    for kind in [
        "admin_sign_in",
        "failed_sign_ins",
        "co_admin_action",
        "edge_warning",
    ] {
        let manifest = manifest("x", json!({ "hears": [kind] }));
        let read = bottleship::plugins::read_files(&[
            ("plugin.json", &manifest),
            ("plugin.wasm", FRIENDLY),
        ]);
        assert!(
            matches!(read, Err(PluginRefused::CodeSectionBad(_))),
            "{kind}: {read:?}"
        );
    }
}

#[tokio::test]
async fn own_is_never_an_address_and_grants_go_with_their_collection() {
    let site = site().await;
    site.collection("Own", None).await;
    let slugs: Vec<String> = site
        .db
        .read(|db| {
            db.prepare("SELECT slug FROM collections")?
                .query_map([], |row| row.get(0))?
                .collect()
        })
        .await
        .unwrap();
    assert_eq!(slugs, vec!["own-collection"]);

    // A plugin granted a collection by its address loses the grant when the
    // collection is deleted, so a new one with the same address isn't its.
    site.collection("Secrets", None).await;
    site.install("named", json!({ "blocks": ["b"], "asks": [{ "capability": "read_collection", "target": "secrets" }] }), FRIENDLY, false, true)
        .await;
    let grants = |site: &Site| {
        let db = site.db.clone();
        async move {
            db.read(|db| {
                db.query_row(
                    "SELECT COUNT(*) FROM capability_grants WHERE holder = 'named' AND target = 'secrets'",
                    [],
                    |row| row.get::<_, i64>(0),
                )
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(grants(&site).await, 1);
    site.db
        .call(|db| db.execute("DELETE FROM collections WHERE slug = 'secrets'", []))
        .await
        .unwrap();
    assert_eq!(grants(&site).await, 0);
}

#[tokio::test]
async fn a_flood_of_calls_to_bottleship_is_cut_off() {
    let site = site().await;
    site.install(
        "hostile",
        json!({ "blocks": ["evil"] }),
        HOSTILE,
        false,
        true,
    )
    .await;
    let code = CodePlugins::new(site.db.clone());
    let flooded = code.call("hostile", "flood", json!({})).await;
    assert!(
        matches!(flooded, Err(CallError::Failed(ref why)) if why.contains("too many calls")),
        "{flooded:?}"
    );
    let log = site
        .db
        .read(|db| bottleship::codeplugins::log_of(db, "hostile"))
        .await
        .unwrap();
    // Its own lines stop at the budget (plus the line saying it failed).
    assert!(
        log.len() <= usize::try_from(bottleship::codeplugins::LOG_CALLS).unwrap() + 1,
        "{}",
        log.len()
    );
}

/// A module importing a function from module `from` (as `f`), or with a
/// table of one entry and no maximum (re-review: self-import, table.grow).
fn module_with(import_from: Option<&str>, uncapped_table: bool) -> Vec<u8> {
    let mut wasm = b"\0asm\x01\0\0\0".to_vec();
    wasm.extend([0x01, 0x04, 0x01, 0x60, 0x00, 0x00]);
    if let Some(module) = import_from {
        let mut body = vec![0x01, u8::try_from(module.len()).unwrap()];
        body.extend(module.as_bytes());
        body.extend([0x01, b'f', 0x00, 0x00]);
        wasm.push(0x02);
        wasm.push(u8::try_from(body.len()).unwrap());
        wasm.extend(body);
    }
    if uncapped_table {
        wasm.extend([0x04, 0x04, 0x01, 0x70, 0x00, 0x01]);
    }
    wasm
}

#[test]
fn self_imports_and_uncapped_tables_are_refused() {
    use bottleship::plugins::PluginRefused;
    let manifest = manifest("x", json!({ "blocks": ["b"] }));
    for (wasm, what) in [
        (module_with(Some("main"), false), "imports itself"),
        (
            module_with(Some("wasi_snapshot_preview1"), false),
            "imports WASI",
        ),
        (module_with(Some("env"), false), "imports from elsewhere"),
        (module_with(None, true), "a table with no maximum"),
    ] {
        let read =
            bottleship::plugins::read_files(&[("plugin.json", &manifest), ("plugin.wasm", &wasm)]);
        assert!(
            matches!(read, Err(PluginRefused::CodeUnsafe(_))),
            "{what}: {read:?}"
        );
    }
    // Bottleship's own functions may be imported.
    let ours = module_with(Some("extism:host/user"), false);
    assert!(
        bottleship::plugins::read_files(&[("plugin.json", &manifest), ("plugin.wasm", &ours)])
            .is_ok()
    );
}
