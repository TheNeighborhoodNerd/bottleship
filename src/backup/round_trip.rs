//! The roadmap's "done when" for step 14: a backup restored onto a fresh
//! install brings back every user, website and setting, including the key
//! file that locks two-factor secrets. The proof is signing in with
//! two-factor after the restore.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::net::IpAddr;
use std::path::Path;

use super::archive::{ArchiveWriter, Item as BackupItem, Note};
use super::lock::{Locking, quick_key};
use super::restore::{InUse, restore_now};
use super::{BackupError, Backups};
use crate::auth::{
    AdminSession, Auth, CodeOutcome, LoginOutcome, SecretKey, Session, SetUpConfirm, SetUpStart,
    TotpSecret,
};
use crate::config::Config;
use crate::db::Db;
use crate::sites::zip::testing::{Item, zip};
use crate::sites::{Found, NewSiteOutcome, Sites, Upload};

const NOW: i64 = 1_800_000_000;
const PASSWORD: &str = "correct horse battery";
const PASSPHRASE: &str = "a long backup passphrase";

fn home() -> IpAddr {
    "192.168.1.20".parse().unwrap()
}

struct Install {
    db: Db,
    auth: Auth,
}

async fn open(dir: &Path) -> Install {
    let db = crate::db::open(&Config::with_data_dir(dir)).await.unwrap();
    let key = SecretKey::load_or_create(dir).unwrap();
    let auth = Auth::new(db.clone(), key);
    Install { db, auth }
}

fn admin(session: &Session) -> AdminSession {
    match session {
        Session::Admin(admin) => admin.clone(),
        Session::TwoStepAdmin(admin) => admin.as_admin(),
        other => panic!("expected an admin, got {other:?}"),
    }
}

/// An install with Sam (an admin with two-factor) and one website.
async fn busy_install(dir: &Path) -> (Install, TotpSecret) {
    let install = open(dir).await;
    let auth = &install.auth;
    auth.create_first_admin("Sam", PASSWORD, NOW).await.unwrap();
    let LoginOutcome::LoggedIn(done) = auth
        .start_login("Sam", PASSWORD, home(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected to be signed in");
    };
    let SetUpStart::Started(details) = auth
        .start_second_step(&admin(&done.session).as_member(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected two-factor set-up to start");
    };
    let code = details.secret.code_at(NOW).unwrap();
    let SetUpConfirm::Done { .. } = auth
        .confirm_second_step(&done.token, &code, home(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected two-factor set-up to finish");
    };

    let sites = Sites::new(install.db.clone());
    let mut file = crate::sites::store::FileStore::new(dir)
        .upload_file()
        .unwrap();
    file.write_all(&zip(&[
        Item::new("index.html", b"<h1>Sam's blog</h1>"),
        Item::new("video.mp4", &[7u8; 300_000]),
    ]))
    .unwrap();
    let upload = Upload {
        file_name: "blog.zip".into(),
        file,
        folder: String::new(),
    };
    let added = sites
        .add(
            &admin(&done.session),
            "blog.example.com",
            None,
            upload,
            home(),
            NOW,
        )
        .await
        .unwrap();
    assert!(matches!(added, NewSiteOutcome::Added(_)));
    (install, details.secret)
}

fn backups(install: &Install) -> Backups {
    Backups::new(install.db.clone(), install.auth.backup_sealer(), None)
}

/// Makes a backup of `install` and copies it to `into` (a download is
/// deleted once sent).
async fn back_up(install: &Install, website_files: bool, into: &Path) -> std::path::PathBuf {
    let backups = backups(install);
    if backups.key().await.unwrap().is_none() {
        backups.set_passphrase(PASSPHRASE.into()).await.unwrap();
    }
    let download = backups.make_for_download(website_files, NOW).await.unwrap();
    let copy = into.join(&download.name);
    std::fs::copy(&download.path, &copy).unwrap();
    copy
}

async fn home_page(install: &Install) -> Vec<u8> {
    let live: i64 = install
        .db
        .call(|db| db.query_row("SELECT live_version FROM sites", [], |row| row.get(0)))
        .await
        .unwrap();
    let sites = Sites::new(install.db.clone());
    let found = sites
        .find(crate::sites::VersionId::new(live), "index.html".into())
        .await
        .unwrap();
    let Found::File(file) = found else {
        panic!("expected the front page, got {found:?}");
    };
    match file.body {
        crate::sites::FileBody::OnDisk(path) => std::fs::read(path).unwrap(),
        crate::sites::FileBody::Stored(bytes) => bytes,
    }
}

#[tokio::test]
async fn a_backup_restored_on_a_fresh_install_brings_everything_back() {
    let old_dir = tempfile::tempdir().unwrap();
    let (old, secret) = busy_install(old_dir.path()).await;
    let saved = tempfile::tempdir().unwrap();
    let backup = back_up(&old, true, saved.path()).await;
    // The backup is locked: nothing readable inside.
    let bytes = std::fs::read(&backup).unwrap();
    assert!(!bytes.windows(9).any(|w| w == b"Sam's blo"));
    assert!(!bytes.windows(15).any(|w| w == b"SQLite format 3"));

    let new_dir = tempfile::tempdir().unwrap();
    let restored = restore_now(
        new_dir.path(),
        std::fs::File::open(&backup).unwrap(),
        PASSPHRASE,
        NOW,
    )
    .unwrap();
    assert!(restored.note.website_files);
    assert_eq!(restored.note.layout, crate::db::known_layout());

    let new = open(new_dir.path()).await;
    // Sam signs in with password and two-factor: the key file came back.
    let later = NOW + 120;
    let LoginOutcome::CodeNeeded { pending } = new
        .auth
        .start_login("Sam", PASSWORD, home(), later)
        .await
        .unwrap()
    else {
        panic!("expected to be asked for Sam's code");
    };
    let code = secret.code_at(later).unwrap();
    let outcome = new
        .auth
        .finish_login_with_code(&pending, &code, home(), later)
        .await
        .unwrap();
    assert!(
        matches!(outcome, CodeOutcome::LoggedIn(done) if matches!(done.session, Session::TwoStepAdmin(_)))
    );

    // Restored files are Bottleship's alone, like the key file it makes itself.
    {
        use std::os::unix::fs::PermissionsExt;
        for name in [crate::auth::KEY_FILE, crate::config::DATABASE_FILE] {
            let mode = std::fs::metadata(new_dir.path().join(name))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "{name} can be read by others: {mode:o}");
        }
    }

    // The website, with its files on disk.
    assert_eq!(home_page(&new).await, b"<h1>Sam's blog</h1>");
    // The backup passphrase too (scheduled backups carry on).
    assert!(backups(&new).key().await.unwrap().is_some());
    // The work folders are gone on both sides.
    assert!(
        !old_dir
            .path()
            .join(super::make::WORK)
            .read_dir()
            .unwrap()
            .any(|_| true)
    );
}

#[tokio::test]
async fn a_wrong_passphrase_or_damaged_backup_changes_nothing() {
    let old_dir = tempfile::tempdir().unwrap();
    let (old, _) = busy_install(old_dir.path()).await;
    let saved = tempfile::tempdir().unwrap();
    let backup = back_up(&old, true, saved.path()).await;

    let target = tempfile::tempdir().unwrap();
    let wrong = restore_now(
        target.path(),
        std::fs::File::open(&backup).unwrap(),
        "not the passphrase",
        NOW,
    );
    assert!(matches!(wrong, Err(BackupError::Lock(_))), "{wrong:?}");

    let mut damaged = std::fs::read(&backup).unwrap();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 0x40;
    let refused = restore_now(target.path(), &damaged[..], PASSPHRASE, NOW);
    assert!(refused.is_err());
    let cut = restore_now(
        target.path(),
        &damaged[..damaged.len() / 3],
        PASSPHRASE,
        NOW,
    );
    assert!(cut.is_err());

    // Nothing but Bottleship's lock file was left in the folder.
    let left: Vec<_> = target
        .path()
        .read_dir()
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, vec![std::ffi::OsString::from(super::restore::IN_USE)]);
}

#[tokio::test]
async fn a_restore_over_existing_data_keeps_the_old_data_aside() {
    let old_dir = tempfile::tempdir().unwrap();
    let (old, _) = busy_install(old_dir.path()).await;
    let saved = tempfile::tempdir().unwrap();
    let backup = back_up(&old, false, saved.path()).await;
    old.db.close().await;

    // Website files left out: the ones in place are kept as they are.
    let site_files = old_dir.path().join(crate::sites::store::FOLDER);
    let before: Vec<_> = walk(&site_files);
    let restored = restore_now(
        old_dir.path(),
        std::fs::File::open(&backup).unwrap(),
        PASSPHRASE,
        NOW + 60,
    )
    .unwrap();
    assert!(!restored.note.website_files);
    let kept = restored.kept_old.unwrap();
    assert!(kept.join(crate::config::DATABASE_FILE).is_file());
    assert!(kept.join(crate::auth::KEY_FILE).is_file());
    assert_eq!(walk(&site_files), before);
    let again = open(old_dir.path()).await;
    assert_eq!(home_page(&again).await, b"<h1>Sam's blog</h1>");
}

fn walk(folder: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in folder.read_dir().unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else {
            found.push(path);
        }
    }
    found.sort();
    found
}

#[tokio::test]
async fn a_backup_from_a_newer_bottleship_is_refused() {
    let key = quick_key(PASSPHRASE);
    let locking = Locking::start(Vec::new(), &key).unwrap();
    let note = Note {
        bottleship_version: "9.0.0".into(),
        layout: crate::db::known_layout() + 1,
        made_at: NOW,
        website_files: false,
    };
    let mut archive = ArchiveWriter::start(locking, &note).unwrap();
    archive
        .add(&BackupItem::KeyFile, 32, &mut &[1u8; 32][..])
        .unwrap();
    let bytes = archive.finish().unwrap().finish().unwrap();
    let target = tempfile::tempdir().unwrap();
    let refused = restore_now(target.path(), &bytes[..], PASSPHRASE, NOW);
    assert!(
        matches!(refused, Err(BackupError::Newer { .. })),
        "{refused:?}"
    );
}

#[tokio::test]
async fn no_restore_while_bottleship_is_running_on_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let _running = InUse::take(dir.path()).unwrap();
    let refused = restore_now(dir.path(), &b"anything"[..], PASSPHRASE, NOW);
    assert!(matches!(refused, Err(BackupError::InUse)), "{refused:?}");
}

#[tokio::test]
async fn scheduled_backups_keep_three_days_and_one_long_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (install, _) = busy_install(dir.path()).await;
    let backups = backups(&install);
    // Not on yet, and no passphrase: nothing happens.
    assert!(!backups.run_if_due(NOW).await.unwrap());
    backups.set_schedule(true, 3 * 60, true).await.unwrap();

    // On, but no passphrase: the failure is shown, not hidden.
    assert!(backups.run_if_due(NOW).await.unwrap());
    let settings = backups.settings().await.unwrap();
    assert!(settings.last_problem.unwrap().contains("passphrase"));

    backups.set_passphrase(PASSPHRASE.into()).await.unwrap();
    let day = 24 * 60 * 60;
    for number in 1..=16 {
        let at = NOW + number * day;
        assert!(backups.run_if_due(at).await.unwrap(), "day {number}");
        assert!(
            !backups.run_if_due(at + 60).await.unwrap(),
            "day {number} again"
        );
    }
    let settings = backups.settings().await.unwrap();
    assert_eq!(settings.last_problem, None);
    let kept = backups.kept().unwrap();
    let dailies: Vec<_> = kept.iter().filter(|b| !b.long).collect();
    let longs: Vec<_> = kept.iter().filter(|b| b.long).collect();
    assert_eq!(dailies.len(), 3);
    assert_eq!(longs.len(), 1);
    // Day 1 was set aside, then day 15 replaced it.
    assert_eq!(longs[0].made_at, NOW + 15 * day);
    assert!(backups.same_disk());
}

/// A restore from the first-run screen (nothing kept aside) never replaces
/// a Bottleship that has accounts, even if it got as far as being staged.
#[tokio::test]
async fn a_first_run_restore_never_replaces_a_bottleship_with_accounts() {
    let old_dir = tempfile::tempdir().unwrap();
    let (old, _) = busy_install(old_dir.path()).await;
    let saved = tempfile::tempdir().unwrap();
    let backup = back_up(&old, true, saved.path()).await;

    let dir = tempfile::tempdir().unwrap();
    let other = open(dir.path()).await;
    other
        .auth
        .create_first_admin("Robin", PASSWORD, NOW)
        .await
        .unwrap();
    other.db.close().await;
    super::restore::stage(
        dir.path(),
        std::fs::File::open(&backup).unwrap(),
        PASSPHRASE,
        false,
        NOW,
        &crate::auth::HashingGate::unlimited(),
    )
    .unwrap();
    assert_eq!(super::restore::apply_staged(dir.path()).unwrap(), None);
    assert!(!super::restore::is_staged(dir.path()));
    let again = open(dir.path()).await;
    let LoginOutcome::LoggedIn(_) = again
        .auth
        .start_login("Robin", PASSWORD, home(), NOW)
        .await
        .unwrap()
    else {
        panic!("Robin's Bottleship should be untouched");
    };
}

/// A first-run restore that stopped after the database was moved in (power
/// cut, say) is finished at the next start, key file included: the guard
/// against replacing a Bottleship with accounts must not throw the rest away.
#[tokio::test]
async fn a_first_run_restore_cut_off_halfway_is_finished_at_the_next_start() {
    let old_dir = tempfile::tempdir().unwrap();
    let (old, secret) = busy_install(old_dir.path()).await;
    let saved = tempfile::tempdir().unwrap();
    let backup = back_up(&old, true, saved.path()).await;

    // A fresh Bottleship, no accounts, as the first-run screen sees it.
    let dir = tempfile::tempdir().unwrap();
    open(dir.path()).await.db.close().await;
    super::restore::stage(
        dir.path(),
        std::fs::File::open(&backup).unwrap(),
        PASSPHRASE,
        false,
        NOW,
        &crate::auth::HashingGate::unlimited(),
    )
    .unwrap();
    // Stops after the database is in place, before the key file.
    assert!(super::restore::apply_staged_for_test(dir.path(), 1).is_err());
    // The next start finishes it.
    assert!(super::restore::apply_staged(dir.path()).unwrap().is_some());
    assert!(!super::restore::is_staged(dir.path()));

    // Sam's two-factor works, so the key file is the backup's.
    let new = open(dir.path()).await;
    let later = NOW + 120;
    let LoginOutcome::CodeNeeded { pending } = new
        .auth
        .start_login("Sam", PASSWORD, home(), later)
        .await
        .unwrap()
    else {
        panic!("expected to be asked for Sam's code");
    };
    let code = secret.code_at(later).unwrap();
    assert!(matches!(
        new.auth
            .finish_login_with_code(&pending, &code, home(), later)
            .await
            .unwrap(),
        CodeOutcome::LoggedIn(_)
    ));
    assert_eq!(home_page(&new).await, b"<h1>Sam's blog</h1>");
}

/// Stretching a backup passphrase counts as one password hash: with every
/// place taken, setting a passphrase or unlocking a backup waits (#13).
#[tokio::test]
async fn backup_passphrase_stretching_waits_for_the_hashing_limit() {
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    let (install, _) = busy_install(dir.path()).await;
    let saved = tempfile::tempdir().unwrap();
    let backup = back_up(&install, false, saved.path()).await;
    let gate = install.auth.hashing_gate();
    let limited = backups(&install).sharing_hashing_limit(gate.clone());

    let mut places = Vec::new();
    for _ in 0..3 {
        places.push(gate.hold().await.unwrap());
    }

    // Setting a passphrase waits.
    let waiting = tokio::time::timeout(
        Duration::from_millis(300),
        limited.set_passphrase("another long passphrase".into()),
    )
    .await;
    assert!(waiting.is_err(), "it should wait for a free place");

    // So does unlocking a backup on the first-run screen.
    let other = tempfile::tempdir().unwrap();
    let (path, data_dir, hashing) = (backup.clone(), other.path().to_path_buf(), gate.clone());
    let unlocking = tokio::task::spawn_blocking(move || {
        super::restore::stage(
            &data_dir,
            std::fs::File::open(path).unwrap(),
            PASSPHRASE,
            false,
            NOW,
            &hashing,
        )
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!unlocking.is_finished(), "unlocking should wait");

    // A place frees up: both go through.
    places.pop();
    assert!(unlocking.await.unwrap().is_ok());
    drop(places);
    limited
        .set_passphrase("another long passphrase".into())
        .await
        .unwrap();
}
