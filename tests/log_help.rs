//! Log explanation packs from plugins (#31, step B).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use bottleship::log_help::{all, explain};

const MANIFEST: &[u8] =
    br#"{"format":1,"interface":1,"key":"media-help","name":"Media help","version":"1.0.0"}"#;

fn pack(json: &str) -> Vec<(String, Vec<u8>)> {
    vec![
        ("plugin.json".to_string(), MANIFEST.to_vec()),
        ("log-help/media.json".to_string(), json.as_bytes().to_vec()),
    ]
}

async fn fresh() -> (
    tempfile::TempDir,
    bottleship::db::Db,
    bottleship::auth::Auth,
) {
    let folder = tempfile::tempdir().unwrap();
    let config = bottleship::config::Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth =
        bottleship::auth::Auth::new(db.clone(), bottleship::auth::SecretKey::random().unwrap());
    (folder, db, auth)
}

#[tokio::test]
async fn a_switched_on_plugins_pack_is_used_first_and_can_replace_a_built_in_one() {
    let (_folder, db, auth) = fresh().await;
    let json = r#"{"explanations":[
        {"id":"jellyfin-transcode","any":["ffmpeg exited with code 1"],
         "title":"Jellyfin couldn't convert a video",
         "means":"The video converter stopped.","try":"Check the transcode folder has space."},
        {"id":"disk-full","any":["no space left on device"],
         "title":"Your media disk is full",
         "means":"Our words for it.","try":"Delete old recordings."}
    ]}"#;
    let installed = auth.install_plugin_files(pack(json), 1).await.unwrap();
    assert_eq!(installed.as_deref(), Some("media-help"));
    // Installed switched off: only the built-in ones count.
    let found = db.read(all).await.unwrap();
    assert!(explain(&found, "ffmpeg exited with code 1").is_none());
    db.call(|db| {
        db.execute(
            "UPDATE plugins SET enabled = 1 WHERE key = 'media-help'",
            [],
        )
    })
    .await
    .unwrap();
    let found = db.read(all).await.unwrap();
    assert_eq!(
        explain(&found, "[ERR] FFmpeg exited with code 1").map(|e| e.id.as_str()),
        Some("jellyfin-transcode")
    );
    // Same id as a built-in one: the plugin's words, once.
    let full = explain(&found, "write: No space left on device").unwrap();
    assert_eq!(full.title, "Your media disk is full");
    assert_eq!(found.iter().filter(|e| e.id == "disk-full").count(), 1);
    // The built-in ones are all still there.
    assert!(explain(&found, "bind: address already in use").is_some());
    // A plugin's own entries come after the built-in ones (review of #233).
    assert_eq!(
        found.iter().position(|e| e.id == "jellyfin-transcode"),
        Some(found.len() - 1)
    );
}

#[tokio::test]
async fn a_bad_pack_keeps_the_plugin_out() {
    let (_folder, db, auth) = fresh().await;
    // A word too short to match safely.
    let json = r#"{"explanations":[{"id":"x","any":["ab"],"title":"t","means":"m","try":"t"}]}"#;
    assert_eq!(
        auth.install_plugin_files(pack(json), 1).await.unwrap(),
        None
    );
    let plugins: i64 = db
        .read(|db| db.query_row("SELECT COUNT(*) FROM plugins", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(plugins, 0);
    let refused = bottleship::plugins::read_files(&[
        ("plugin.json", MANIFEST),
        ("log-help/media.json", json.as_bytes()),
    ]);
    assert!(
        matches!(refused, Err(bottleship::plugins::PluginRefused::LogHelp(ref key, _)) if key == "media"),
        "{refused:?}"
    );
}
