//! #497: the one-time setup code, at start and by command.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use bottleship::auth::{Auth, SecretKey};
use bottleship::config::Config;
use bottleship::web::pages::setup::setup_code_banner;

async fn fresh() -> (tempfile::TempDir, Auth) {
    let folder = tempfile::tempdir().unwrap();
    let config = Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth = Auth::new(db, SecretKey::random().unwrap());
    (folder, auth)
}

#[tokio::test]
async fn banner_shows_code_and_warning() {
    let (_folder, auth) = fresh().await;
    let code = auth.issue_setup_code(1, None).await.unwrap().unwrap();
    let banner = setup_code_banner(&code);
    assert!(banner.contains(&code.to_string()));
    assert!(banner.contains("never forward port 8585"));
    assert!(banner.contains("Caddy"));
    assert!(banner.contains("docs/INSTALL.md"));
    assert!(banner.contains("Setup code:"));
}

#[tokio::test]
async fn no_code_once_set_up() {
    let (_folder, auth) = fresh().await;
    auth.create_first_admin("owner", "correct horse battery staple", 1)
        .await
        .unwrap();
    assert!(auth.issue_setup_code(2, None).await.unwrap().is_none());
    assert!(
        auth.issue_setup_code(3, Some("ABCD-EFGH-JKMN".into()))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn setup_code_command_replaces_the_code() {
    let (_folder, auth) = fresh().await;
    let from = "192.168.1.20".parse().unwrap();
    let first = auth.issue_setup_code(1, None).await.unwrap().unwrap();
    let second = auth.issue_setup_code(2, None).await.unwrap().unwrap();
    assert_ne!(first.to_string(), second.to_string());
    use bottleship::auth::setup_code::Checked;
    assert_eq!(
        auth.check_setup_code(&first.to_string(), from, 3)
            .await
            .unwrap(),
        Checked::Wrong
    );
    assert_eq!(
        auth.check_setup_code(&second.to_string(), from, 4)
            .await
            .unwrap(),
        Checked::Right
    );
}

#[tokio::test]
async fn setup_code_command_refuses_when_set_up() {
    // The command prints this and exits 1 when `issue_setup_code` gives None.
    let (_folder, auth) = fresh().await;
    auth.create_first_admin("owner", "correct horse battery staple", 1)
        .await
        .unwrap();
    assert!(auth.issue_setup_code(2, None).await.unwrap().is_none());
    let words = bottleship::web::text::Text::SetupCodeNotNeeded
        .say(bottleship::web::text::Language::English);
    assert_eq!(
        words,
        "Bottleship is already set up. There is no setup code."
    );
}

#[tokio::test]
async fn a_short_preset_is_refused() {
    let (_folder, auth) = fresh().await;
    assert!(
        auth.issue_setup_code(1, Some("ABC-123".into()))
            .await
            .is_err()
    );
}
