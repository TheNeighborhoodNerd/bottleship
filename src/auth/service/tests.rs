#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use super::*;
use crate::auth::{InviteCheck, NewInviteOutcome};
use crate::config::Config;

#[tokio::test]
async fn read_only_auth_queries_do_not_wait_on_the_writer() {
    let folder = tempfile::tempdir().unwrap();
    let db = crate::db::open(&Config::with_data_dir(folder.path()))
        .await
        .unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    let from = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let now = 1_800_000_000;

    let created = auth
        .create_first_admin("owner", "correct horse battery staple", now)
        .await
        .unwrap();
    let account_id = match created {
        NewAccountOutcome::Created(id) => id,
        other => panic!("unexpected create outcome: {other:?}"),
    };

    let logged_in = match auth
        .start_login("owner", "correct horse battery staple", from, now)
        .await
        .unwrap()
    {
        LoginOutcome::LoggedIn(logged_in) => logged_in,
        other => panic!("unexpected login outcome: {other:?}"),
    };
    let token = logged_in.token;
    let admin = match logged_in.session {
        Session::Admin(admin) => admin,
        Session::TwoStepAdmin(admin) => admin.as_admin(),
        other => panic!("unexpected session: {other:?}"),
    };
    let user = admin.as_member();
    let invite_code = match auth
        .make_invite(&admin, Vec::new(), 7, None, from, now)
        .await
        .unwrap()
    {
        NewInviteOutcome::Made(invite) => invite.code,
        other => panic!("unexpected invite outcome: {other:?}"),
    };

    auth.remember_bottleship_address(&admin, "127.0.0.1:8585")
        .await
        .unwrap();

    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let writer = db.clone();
    let slow_write = tokio::spawn(async move {
        writer
            .call(move |connection| {
                let tx = connection.transaction()?;
                tx.execute(
                    "INSERT INTO settings (key, value) VALUES ('slow-auth-test', '1')",
                    [],
                )?;
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                tx.commit()?;
                Ok(())
            })
            .await
    });
    entered_rx.await.unwrap();

    let reset_code = "a".repeat(64);
    let result = tokio::time::timeout(Duration::from_secs(2), async {
        assert!(!auth.must_change_password(account_id).await.unwrap());
        let _ = auth.site_settings().await.unwrap();
        let _ = auth.home_settings().await.unwrap();
        let _ = auth.sign_in_message().await.unwrap();
        auth.remember_bottleship_address(&admin, "127.0.0.1:8585")
            .await
            .unwrap();
        assert!(
            auth.blocked_addresses(&admin, now)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(!auth.activity(&admin, None, 10).await.unwrap().is_empty());
        assert!(auth.own_email(&user).await.unwrap().is_none());
        assert!(!auth.reset_link_is_good(&reset_code, now).await.unwrap());
        assert!(auth.alerts(&admin, now).await.unwrap().is_empty());
        assert!(auth.used_invites(&admin, now).await.unwrap().is_empty());
        assert_eq!(
            auth.check_invite(&invite_code, from, now).await.unwrap(),
            InviteCheck::Good
        );
        assert!(
            auth.invite_for_code(&invite_code, from, now)
                .await
                .unwrap()
                .is_some()
        );
        assert!(auth.confirmed_email_of(account_id).await.unwrap().is_none());
        assert!(auth.ways_in(&user).await.unwrap().has_password);
        assert!(auth.confirmed_lately(&token, now).await.unwrap());
        assert!(auth.passkeys_of(account_id).await.unwrap().is_empty());
        assert!(auth.passkey_domain().await.unwrap().is_none());
        assert!(
            auth.second_step_in_progress(&user, now)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            auth.second_step_in_progress_at_login("pending-token", now)
                .await
                .unwrap()
                .is_none()
        );
    })
    .await;

    let _ = release_tx.send(());
    slow_write.await.unwrap().unwrap();
    result.expect("read-only auth queries waited for the writer");
}

/// #315: a proof of open access made for one account is no good for
/// another's sign-in, and a sign-in for the right account goes through.
#[test]
fn store_session_refuses_a_proof_made_for_another_account() {
    let mut db = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut db).unwrap();
    db.execute_batch(
        "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at) VALUES
           (1, 'Robin', 'robin', 'x', 'member', 1),
           (2, 'Kit', 'kit', 'x', 'member', 1);",
    )
    .unwrap();
    let from = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let login_for = |id: i64| {
        let account = account_by_id(&db, AccountId::new(id)).unwrap().unwrap();
        match PasswordChecked::for_account(account).next(Exposure::HomeNetworkOnly) {
            AfterPassword::Complete(done) => done,
            _ => panic!("a member with no second step finishes at the password"),
        }
    };
    let proof_for = |id: i64| {
        crate::auth::access_ends::check(&db, AccountId::new(id), 10)
            .unwrap()
            .unwrap()
    };

    // Kit's proof with Robin's sign-in: refused, nothing stored.
    let refused = store_session(&db, login_for(1), proof_for(2), from, 10);
    assert!(matches!(refused, Err(AuthError::Interrupted)));
    let stored: i64 = db
        .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(stored, 0);

    // Her own proof: a session.
    let ok = store_session(&db, login_for(1), proof_for(1), from, 10).unwrap();
    assert!(matches!(ok.session, Session::Member(_)));
}

#[tokio::test]
async fn first_admin_uses_up_the_code() {
    let folder = tempfile::tempdir().unwrap();
    let db = crate::db::open(&Config::with_data_dir(folder.path()))
        .await
        .unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    let code = auth
        .issue_setup_code(1, None)
        .await
        .unwrap()
        .expect("a fresh install gets a code");
    let from = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
    let typed = code.to_string();
    assert_eq!(
        auth.check_setup_code(&typed, from, 2).await.unwrap(),
        crate::auth::setup_code::Checked::Right
    );
    auth.create_first_admin("owner", "correct horse battery staple", 3)
        .await
        .unwrap();
    // Used up: nothing stored, nothing matches, and no new one is made.
    assert_eq!(
        auth.check_setup_code(&typed, from, 4).await.unwrap(),
        crate::auth::setup_code::Checked::Wrong
    );
    assert!(auth.issue_setup_code(5, None).await.unwrap().is_none());
    let left: i64 = db
        .read(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM settings WHERE key LIKE 'setup_code%'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// The password counts for 10 minutes after the last admin action, an hour at
/// most, in that browser only, and nothing but the password brings it back
/// (#636).
#[tokio::test]
async fn admin_work_keeps_the_password_fresh_for_an_hour_at_most() {
    const MINUTE: i64 = 60;
    const PASSWORD: &str = "correct horse battery staple";
    let folder = tempfile::tempdir().unwrap();
    let db = crate::db::open(&Config::with_data_dir(folder.path()))
        .await
        .unwrap();
    let auth = Auth::new(db, SecretKey::random().unwrap());
    let from = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let start = 1_800_000_000;
    let NewAccountOutcome::Created(account) = auth
        .create_first_admin("owner", PASSWORD, start)
        .await
        .unwrap()
    else {
        panic!("the first admin wasn't made");
    };
    let mut tokens = Vec::new();
    for _ in 0..3 {
        match auth
            .start_login("owner", PASSWORD, from, start)
            .await
            .unwrap()
        {
            LoginOutcome::LoggedIn(logged_in) => tokens.push(logged_in.token),
            other => panic!("unexpected login outcome: {other:?}"),
        }
    }
    let (busy, idle, late) = (&tokens[0], &tokens[1], &tokens[2]);

    // At work every 9 minutes: never asked, until the hour is over.
    for minutes in [9, 18, 27, 36, 45, 54] {
        let at = start + minutes * MINUTE;
        assert!(auth.confirmed_lately(busy, at).await.unwrap(), "{minutes}");
        auth.note_admin_action(busy, at).await.unwrap();
    }
    let hour = start + 60 * MINUTE;
    assert!(auth.confirmed_lately(busy, hour - 1).await.unwrap());
    assert!(!auth.confirmed_lately(busy, hour).await.unwrap());
    auth.note_admin_action(busy, hour).await.unwrap();
    assert!(!auth.confirmed_lately(busy, hour).await.unwrap());

    // The same person's other browser got nothing from that work.
    let ten = start + 10 * MINUTE;
    assert!(auth.confirmed_lately(idle, ten - 1).await.unwrap());
    assert!(!auth.confirmed_lately(idle, ten).await.unwrap());

    // Once the 10 minutes are over, an action doesn't bring them back.
    auth.note_admin_action(late, ten).await.unwrap();
    assert!(!auth.confirmed_lately(late, ten).await.unwrap());
    assert!(!auth.confirmed_lately(late, ten + 1).await.unwrap());
    assert!(
        !auth
            .confirmed_lately("no such session", start)
            .await
            .unwrap()
    );

    // The password does, for that browser, and the hour starts again.
    assert_eq!(
        auth.confirm_it_is_you(account, late, PASSWORD, from, hour)
            .await
            .unwrap(),
        crate::auth::Proof::Proved
    );
    assert!(auth.confirmed_lately(late, hour + 1).await.unwrap());
    assert!(!auth.confirmed_lately(idle, hour + 1).await.unwrap());
}
