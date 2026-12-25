//! The step 36 review's M1, alone in its own test program (if Bottleship
//! read past the plugin's memory, this whole process would crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[tokio::test]
async fn a_lying_output_length_is_refused_not_read() {
    let folder = tempfile::tempdir().unwrap();
    let config = bottleship::config::Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth =
        bottleship::auth::Auth::new(db.clone(), bottleship::auth::SecretKey::random().unwrap());
    let manifest = br#"{"format":1,"interface":1,"key":"hostile","name":"Hostile","version":"1.0.0","code":{"blocks":["evil"]}}"#;
    let files = vec![
        ("plugin.json".to_string(), manifest.to_vec()),
        (
            "plugin.wasm".to_string(),
            include_bytes!("data/plugins/hostile.wasm").to_vec(),
        ),
    ];
    auth.install_plugin_files(files, 1).await.unwrap().unwrap();
    db.call(|db| db.execute("UPDATE plugins SET enabled = 1, signed = 1", []))
        .await
        .unwrap();
    let code = bottleship::codeplugins::CodePlugins::new(db.clone());
    let answer = code.call("hostile", "smash", serde_json::json!({})).await;
    assert!(answer.is_err(), "{answer:?}");
}
