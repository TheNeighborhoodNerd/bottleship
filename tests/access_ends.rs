//! Time-limited access (#315): an invite can give an account N days, then it
//! is locked. Tested through `bottleship::auth::Auth`, the doorway the rest
//! of Bottleship uses.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::IpAddr;
use std::sync::Arc;

use bottleship::auth::{
    ACCESS_DAYS_MAX, AccessAction, AccountChange, AccountId, AdminSession, Auth, CodeOutcome,
    Event, JoinOutcome, LockReason, LoggedIn, LoginOutcome, NewInviteOutcome, Rank, ResetAsked,
    SecretKey, Session, SetUpConfirm, SetUpStart, UserSession,
};
use bottleship::config::Config;
use bottleship::db::Db;
use bottleship::mail::{Mail, MailSettings, Mailbox, Security};
use tempfile::TempDir;

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 24 * 60 * 60;
const PASSWORD: &str = "correct horse battery";
const ROBINS: &str = "robin's own password";

fn home() -> IpAddr {
    "192.168.1.20".parse().unwrap()
}

fn stranger() -> IpAddr {
    "192.168.104.7".parse().unwrap()
}

struct Install {
    auth: Auth,
    db: Db,
    sam: AdminSession,
    _folder: TempDir,
}

async fn install() -> Install {
    let folder = tempfile::tempdir().unwrap();
    let config = Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    auth.create_first_admin("Sam", PASSWORD, NOW).await.unwrap();
    let sam = match auth
        .start_login("Sam", PASSWORD, home(), NOW)
        .await
        .unwrap()
    {
        LoginOutcome::LoggedIn(done) => match done.session {
            Session::Admin(admin) => admin,
            other => panic!("expected an admin, got {other:?}"),
        },
        other => panic!("expected Sam to sign in, got {other:?}"),
    };
    Install {
        auth,
        db,
        sam,
        _folder: folder,
    }
}

/// A member who joined at `NOW` with an invite giving `access_days`.
async fn member(install: &Install, name: &str, access_days: Option<u16>) -> (AccountId, LoggedIn) {
    let made = match install
        .auth
        .make_invite(&install.sam, Vec::new(), 1, 1, access_days, home(), NOW)
        .await
        .unwrap()
    {
        NewInviteOutcome::Made(made) => made,
        other => panic!("expected an invite, got {other:?}"),
    };
    let JoinOutcome::Joined(done) = install
        .auth
        .join_with_invite(&made.code, name, ROBINS, stranger(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected {name} to join");
    };
    let id = install
        .auth
        .accounts(&install.sam)
        .await
        .unwrap()
        .into_iter()
        .find(|account| account.username == name)
        .unwrap()
        .id;
    (id, done)
}

async fn sign_in(install: &Install, name: &str, now: i64) -> LoginOutcome {
    install
        .auth
        .start_login(name, ROBINS, home(), now)
        .await
        .unwrap()
}

fn person_of(session: &Session) -> UserSession {
    match session {
        Session::Member(member) => member.clone(),
        other => panic!("expected a member, got {other:?}"),
    }
}

async fn count(install: &Install, sql: &'static str) -> i64 {
    install
        .db
        .call(move |db| db.query_row(sql, [], |row| row.get(0)))
        .await
        .unwrap()
}

async fn sessions_of(install: &Install, id: AccountId) -> i64 {
    install
        .db
        .call(move |db| {
            db.query_row(
                "SELECT COUNT(*) FROM sessions WHERE account_id = ?1",
                [id.get()],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

async fn log_lines(install: &Install, event: Event) -> usize {
    install
        .auth
        .activity(&install.sam, None, 500)
        .await
        .unwrap()
        .into_iter()
        .filter(|entry| entry.event == Some(event))
        .count()
}

/// Sets two-factor up for a signed-in member; gives the secret and recovery codes.
async fn two_factor(
    install: &Install,
    done: &LoggedIn,
    now: i64,
) -> (bottleship::auth::TotpSecret, Vec<String>) {
    let SetUpStart::Started(details) = install
        .auth
        .start_second_step(&person_of(&done.session), now)
        .await
        .unwrap()
    else {
        panic!("expected set-up to start");
    };
    let code = details.secret.code_at(now).unwrap();
    match install
        .auth
        .confirm_second_step(&done.token, &code, home(), now)
        .await
        .unwrap()
    {
        SetUpConfirm::Done { recovery_codes, .. } => (details.secret, recovery_codes),
        other => panic!("expected set-up to finish, got {other:?}"),
    }
}

async fn confirmed_email(install: &Install, id: AccountId, address: &'static str) {
    install
        .db
        .call(move |db| {
            db.execute(
                "UPDATE accounts SET email = ?1, email_key = ?1, email_confirmed = 1 WHERE id = ?2",
                (address, id.get()),
            )
        })
        .await
        .unwrap();
}

// ----- every way in ---------------------------------------------------------

#[tokio::test]
async fn the_password_is_refused_the_second_the_time_is_up_and_only_after_it_is_right() {
    let install = install().await;
    let (id, _) = member(&install, "Robin", Some(1)).await;
    let end = NOW + DAY;

    // One second before: in.
    assert!(matches!(
        sign_in(&install, "Robin", end - 1).await,
        LoginOutcome::LoggedIn(_)
    ));
    let before = sessions_of(&install, id).await;

    // At the end (<= now): refused, with no new session and a log line.
    assert_eq!(
        sign_in(&install, "Robin", end).await,
        LoginOutcome::AccessEnded
    );
    assert_eq!(sessions_of(&install, id).await, before);
    assert_eq!(
        log_lines(&install, Event::SignInRefusedAccessEnded).await,
        1
    );

    // A wrong password still says "not right": a guesser learns nothing.
    assert_eq!(
        install
            .auth
            .start_login("Robin", "not the password", home(), end)
            .await
            .unwrap(),
        LoginOutcome::WrongUsernameOrPassword
    );
    assert_eq!(
        log_lines(&install, Event::SignInRefusedAccessEnded).await,
        1
    );
}

#[tokio::test]
async fn a_member_with_a_code_is_asked_for_it_first_and_refused_after() {
    let install = install().await;
    let (id, done) = member(&install, "Robin", Some(1)).await;
    let (secret, recovery) = two_factor(&install, &done, NOW + 10).await;
    let late = NOW + DAY + 5;

    // The code is asked for either way: someone with only the password
    // learns nothing.
    let LoginOutcome::CodeNeeded { pending } = sign_in(&install, "Robin", late).await else {
        panic!("expected to be asked for a code");
    };
    assert_eq!(
        log_lines(&install, Event::SignInRefusedAccessEnded).await,
        0
    );
    // A wrong code is still a wrong code.
    assert_eq!(
        install
            .auth
            .finish_login_with_code(&pending, "000000", home(), late)
            .await
            .unwrap(),
        CodeOutcome::WrongCode
    );
    let sessions = sessions_of(&install, id).await;
    // The right code: now it is said.
    let code = secret.code_at(late).unwrap();
    assert_eq!(
        install
            .auth
            .finish_login_with_code(&pending, &code, home(), late)
            .await
            .unwrap(),
        CodeOutcome::AccessEnded
    );
    assert_eq!(sessions_of(&install, id).await, sessions);
    assert_eq!(
        log_lines(&install, Event::SignInRefusedAccessEnded).await,
        1
    );

    // A recovery code is the same.
    let LoginOutcome::CodeNeeded { pending } = sign_in(&install, "Robin", late).await else {
        panic!("expected to be asked for a code");
    };
    assert_eq!(
        install
            .auth
            .finish_login_with_code(&pending, &recovery[0], home(), late)
            .await
            .unwrap(),
        CodeOutcome::AccessEnded
    );
    assert_eq!(sessions_of(&install, id).await, sessions);
}

#[tokio::test]
async fn a_session_ends_at_the_next_request_and_so_do_all_the_others() {
    let install = install().await;
    let (id, first) = member(&install, "Robin", Some(1)).await;
    let second = match sign_in(&install, "Robin", NOW + 60).await {
        LoginOutcome::LoggedIn(done) => done,
        other => panic!("expected a sign-in, got {other:?}"),
    };
    assert_eq!(sessions_of(&install, id).await, 2);
    let during = NOW + DAY - 10;
    assert!(
        install
            .auth
            .session_for_token(&first.token, during)
            .await
            .unwrap()
            .is_some()
    );

    // The end passes: the next request is signed out, and every session
    // row of the account is gone.
    let after = NOW + DAY;
    assert_eq!(
        install
            .auth
            .session_for_token(&first.token, after)
            .await
            .unwrap(),
        None
    );
    assert_eq!(sessions_of(&install, id).await, 0);
    assert_eq!(
        install
            .auth
            .session_for_token(&second.token, after)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn giving_more_time_opens_every_way_in_again() {
    let install = install().await;
    let (id, done) = member(&install, "Robin", Some(1)).await;
    let late = NOW + 2 * DAY;
    assert_eq!(
        sign_in(&install, "Robin", late).await,
        LoginOutcome::AccessEnded
    );
    assert_eq!(
        install
            .auth
            .session_for_token(&done.token, late)
            .await
            .unwrap(),
        None
    );
    // Locked by the job, then given 7 days from now (the later of now and the end).
    let mail = Mail::new(
        install.db.clone(),
        install.auth.mail_sealer(),
        Arc::new(Mailbox::default()),
    );
    install.auth.watch_access_once(&mail, late).await.unwrap();
    assert_eq!(
        install
            .auth
            .change_access(&install.sam, id, AccessAction::GiveTime(7), home(), late)
            .await
            .unwrap(),
        AccountChange::Done
    );
    assert!(matches!(
        sign_in(&install, "Robin", late + 1).await,
        LoginOutcome::LoggedIn(_)
    ));
    // And it ends again after the new time.
    assert_eq!(
        sign_in(&install, "Robin", late + 7 * DAY).await,
        LoginOutcome::AccessEnded
    );
}

#[tokio::test]
async fn no_end_also_opens_an_account_whose_time_ran_out() {
    let install = install().await;
    let (id, _) = member(&install, "Robin", Some(1)).await;
    let late = NOW + 3 * DAY;
    assert_eq!(
        sign_in(&install, "Robin", late).await,
        LoginOutcome::AccessEnded
    );
    assert_eq!(
        install
            .auth
            .change_access(&install.sam, id, AccessAction::NoEnd, home(), late)
            .await
            .unwrap(),
        AccountChange::Done
    );
    assert!(matches!(
        sign_in(&install, "Robin", late + 1000 * DAY).await,
        LoginOutcome::LoggedIn(_)
    ));
}

// ----- an admin's lock ------------------------------------------------------

#[tokio::test]
async fn locking_by_hand_signs_them_out_and_unlock_brings_them_back() {
    let install = install().await;
    let (id, done) = member(&install, "Robin", None).await;
    let _ = sign_in(&install, "Robin", NOW + 5).await;
    assert_eq!(
        install
            .auth
            .change_access(&install.sam, id, AccessAction::LockNow, home(), NOW + 10)
            .await
            .unwrap(),
        AccountChange::Done
    );
    assert_eq!(sessions_of(&install, id).await, 0);
    assert_eq!(log_lines(&install, Event::AccountLocked).await, 1);
    assert_eq!(
        install
            .auth
            .session_for_token(&done.token, NOW + 11)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        sign_in(&install, "Robin", NOW + 12).await,
        LoginOutcome::AccessEnded
    );
    let listing = install
        .auth
        .account(&install.sam, id)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(listing.locked, Some((_, LockReason::ByAdmin))));

    assert_eq!(
        install
            .auth
            .change_access(&install.sam, id, AccessAction::Unlock, home(), NOW + 20)
            .await
            .unwrap(),
        AccountChange::Done
    );
    assert_eq!(log_lines(&install, Event::AccountUnlocked).await, 1);
    assert!(matches!(
        sign_in(&install, "Robin", NOW + 21).await,
        LoginOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn an_ended_lock_cannot_be_unlocked_only_given_time() {
    let install = install().await;
    let (id, _) = member(&install, "Robin", Some(1)).await;
    let mail = Mail::new(
        install.db.clone(),
        install.auth.mail_sealer(),
        Arc::new(Mailbox::default()),
    );
    install
        .auth
        .watch_access_once(&mail, NOW + 2 * DAY)
        .await
        .unwrap();
    assert_eq!(
        install
            .auth
            .change_access(
                &install.sam,
                id,
                AccessAction::Unlock,
                home(),
                NOW + 2 * DAY
            )
            .await
            .unwrap(),
        AccountChange::CantUnlock
    );
    assert_eq!(
        install
            .auth
            .change_access(&install.sam, id, AccessAction::GiveTime(0), home(), NOW)
            .await
            .unwrap(),
        AccountChange::BadDays
    );
    assert_eq!(
        install
            .auth
            .change_access(
                &install.sam,
                id,
                AccessAction::GiveTime(ACCESS_DAYS_MAX + 1),
                home(),
                NOW
            )
            .await
            .unwrap(),
        AccountChange::BadDays
    );
}

// ----- the rank rule --------------------------------------------------------

#[tokio::test]
async fn only_the_rank_rule_lets_an_admin_change_access() {
    let install = install().await;
    let (robin, _) = member(&install, "Robin", Some(30)).await;
    let (kit, _) = member(&install, "Kit", None).await;
    let (lee, _) = member(&install, "Lee", None).await;
    let sam_id = install
        .auth
        .accounts(&install.sam)
        .await
        .unwrap()
        .into_iter()
        .find(|account| account.username == "Sam")
        .unwrap()
        .id;

    // Sam (the Admin) makes Kit and Lee Co-Admins.
    for who in [kit, lee] {
        assert_eq!(
            install
                .auth
                .set_rank(&install.sam, who, Rank::CoAdmin, home(), NOW)
                .await
                .unwrap(),
            AccountChange::Done
        );
    }
    let kit_session = match sign_in_as(&install, "Kit", NOW + 1).await.session {
        Session::Admin(admin) => admin,
        other => panic!("expected a Co-Admin, got {other:?}"),
    };

    // A Co-Admin can't act on another Co-Admin, on the Admin or on themselves.
    for target in [lee, sam_id, kit] {
        let answer = install
            .auth
            .change_access(&kit_session, target, AccessAction::LockNow, home(), NOW + 2)
            .await
            .unwrap();
        assert!(
            matches!(answer, AccountChange::Outranked | AccountChange::IsYou),
            "{answer:?}"
        );
    }
    // The Admin can't change an admin's access either (admins never run out).
    assert_eq!(
        install
            .auth
            .change_access(&install.sam, lee, AccessAction::LockNow, home(), NOW + 2)
            .await
            .unwrap(),
        AccountChange::IsAdmin
    );
    assert_eq!(
        install
            .auth
            .change_access(&install.sam, sam_id, AccessAction::LockNow, home(), NOW + 2)
            .await
            .unwrap(),
        AccountChange::IsYou
    );
    // A Co-Admin can act on a member.
    assert_eq!(
        install
            .auth
            .change_access(&kit_session, robin, AccessAction::LockNow, home(), NOW + 3)
            .await
            .unwrap(),
        AccountChange::Done
    );
}

async fn sign_in_as(install: &Install, name: &str, now: i64) -> LoggedIn {
    match sign_in(install, name, now).await {
        LoginOutcome::LoggedIn(done) => done,
        other => panic!("expected {name} to sign in, got {other:?}"),
    }
}

#[tokio::test]
async fn promotion_clears_the_end_and_a_locked_account_must_be_unlocked_first() {
    let install = install().await;
    let (robin, _) = member(&install, "Robin", Some(30)).await;
    let (kit, _) = member(&install, "Kit", Some(30)).await;

    install
        .auth
        .change_access(&install.sam, kit, AccessAction::LockNow, home(), NOW + 1)
        .await
        .unwrap();
    assert_eq!(
        install
            .auth
            .set_rank(&install.sam, kit, Rank::CoAdmin, home(), NOW + 2)
            .await
            .unwrap(),
        AccountChange::IsLocked
    );

    assert_eq!(
        install
            .auth
            .set_rank(&install.sam, robin, Rank::CoAdmin, home(), NOW + 2)
            .await
            .unwrap(),
        AccountChange::Done
    );
    let listing = install
        .auth
        .account(&install.sam, robin)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(listing.access_until, None);
    assert_eq!(listing.locked, None);
    assert_eq!(log_lines(&install, Event::AccessChanged).await, 1);
    // And an admin never ends: even long after, they sign in.
    assert!(matches!(
        sign_in(&install, "Robin", NOW + 400 * DAY).await,
        LoginOutcome::LoggedIn(_)
    ));
    // Back to a member: no end is given.
    install
        .auth
        .set_rank(&install.sam, robin, Rank::User, home(), NOW + 3)
        .await
        .unwrap();
    let listing = install
        .auth
        .account(&install.sam, robin)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(listing.access_until, None);
}

#[tokio::test]
async fn the_database_refuses_an_end_or_a_lock_on_an_admin() {
    let install = install().await;
    let refused = install
        .db
        .call(|db| {
            Ok((
                db.execute("UPDATE accounts SET access_until = 5 WHERE role = 'admin'", [])
                    .is_err(),
                db.execute(
                    "UPDATE accounts SET locked_at = 5, locked_reason = 'by_admin' WHERE role = 'admin'",
                    [],
                )
                .is_err(),
            ))
        })
        .await
        .unwrap();
    assert_eq!(refused, (true, true));
}

// ----- passwords and email --------------------------------------------------

#[tokio::test]
async fn reset_by_email_sends_nothing_to_an_ended_account_and_old_links_stop_working() {
    let install = install().await;
    let (id, _) = member(&install, "Robin", Some(10)).await;
    confirmed_email(&install, id, "robin@example.com").await;

    // While open, a link is made.
    let ResetAsked::Send { code, .. } = install
        .auth
        .ask_for_reset("robin@example.com", home(), NOW + 1)
        .await
        .unwrap()
    else {
        panic!("expected a link for an open account");
    };
    assert!(
        install
            .auth
            .reset_link_is_good(&code, NOW + 2)
            .await
            .unwrap()
    );
    // After the end: no new link, the same words, and the old link is not valid.
    let late = NOW + 11 * DAY;
    assert_eq!(
        install
            .auth
            .ask_for_reset("robin@example.com", home(), late)
            .await
            .unwrap(),
        ResetAsked::Nothing
    );
    assert!(!install.auth.reset_link_is_good(&code, late).await.unwrap());
    assert!(matches!(
        install
            .auth
            .reset_with_link(&code, "a brand new password", home(), late)
            .await
            .unwrap(),
        bottleship::auth::LinkReset::NotValid
    ));
}

#[tokio::test]
async fn the_help_form_for_no_email_does_nothing_for_an_ended_account() {
    let install = install().await;
    let _ = member(&install, "Robin", Some(1)).await;
    let late = NOW + 2 * DAY;
    let answer = install
        .auth
        .alert_admins("Robin", home(), late)
        .await
        .unwrap();
    assert!(
        matches!(answer, bottleship::auth::AlertAsked::Nothing),
        "{answer:?}"
    );
    assert_eq!(
        count(&install, "SELECT COUNT(*) FROM admin_alerts").await,
        0
    );
}

// ----- the job --------------------------------------------------------------

async fn mail_with_box(install: &Install) -> (Mail, Arc<Mailbox>) {
    let mailbox = Arc::new(Mailbox::default());
    let mail = Mail::new(
        install.db.clone(),
        install.auth.mail_sealer(),
        mailbox.clone(),
    );
    mail.save(
        MailSettings {
            preset: "fastmail".into(),
            host: "smtp.fastmail.com".into(),
            port: 465,
            security: Security::Tls,
            username: "sam@example.com".into(),
            from_address: "sam@example.com".into(),
            from_name: "Sam's Bottleship".into(),
            link_address: "bottleship.lan:8585".into(),
            trusted_certificate: None,
            last_problem: None,
            last_sent_at: None,
        },
        Some("secret".into()),
    )
    .await
    .unwrap();
    (mail, mailbox)
}

#[tokio::test]
async fn the_job_locks_once_logs_once_and_leaves_admins_and_future_ends_alone() {
    let install = install().await;
    let (robin, _) = member(&install, "Robin", Some(1)).await;
    let (_, _) = member(&install, "Kit", Some(30)).await;
    let (_, _) = member(&install, "Lee", None).await;
    let (mail, _) = mail_with_box(&install).await;
    let at = NOW + DAY + 30;

    install.auth.watch_access_once(&mail, at).await.unwrap();
    let listing = install
        .auth
        .account(&install.sam, robin)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(listing.locked, Some((when, LockReason::Ended)) if when == at));
    assert_eq!(log_lines(&install, Event::AccessEnded).await, 1);
    assert_eq!(
        count(
            &install,
            "SELECT COUNT(*) FROM event_outbox WHERE kind = 'member_expired'"
        )
        .await,
        1
    );
    // Only Robin is locked.
    assert_eq!(
        count(
            &install,
            "SELECT COUNT(*) FROM accounts WHERE locked_at IS NOT NULL"
        )
        .await,
        1
    );

    // A second run does nothing more.
    install
        .auth
        .watch_access_once(&mail, at + 600)
        .await
        .unwrap();
    assert_eq!(log_lines(&install, Event::AccessEnded).await, 1);
    assert_eq!(
        count(
            &install,
            "SELECT COUNT(*) FROM event_outbox WHERE kind = 'member_expired'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn the_warning_goes_once_at_three_days_and_never_without_a_confirmed_email() {
    let install = install().await;
    let (robin, _) = member(&install, "Robin", Some(10)).await;
    let (kit, _) = member(&install, "Kit", Some(10)).await;
    let (short, _) = member(&install, "Lee", Some(3)).await;
    let (_, _) = member(&install, "Pat", Some(10)).await;
    confirmed_email(&install, robin, "robin@example.com").await;
    confirmed_email(&install, short, "lee@example.com").await;
    // Kit has an address nobody confirmed.
    install
        .db
        .call(move |db| {
            db.execute(
                "UPDATE accounts SET email = 'kit@example.com', email_key = 'kit@example.com' WHERE id = ?1",
                [kit.get()],
            )
        })
        .await
        .unwrap();
    let (mail, mailbox) = mail_with_box(&install).await;

    // Seven days in: ten-day accounts have three days left; the three-day
    // account (set at join) is never warned.
    let seven = NOW + 7 * DAY;
    install
        .auth
        .watch_access_once(&mail, seven - DAY)
        .await
        .unwrap();
    assert!(mailbox.sent().is_empty(), "no warning four days out");
    install.auth.watch_access_once(&mail, seven).await.unwrap();
    let sent = mailbox.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].text.contains("robin@example.com"));
    assert!(sent[0].text.contains("ends on"));

    // Not again, now or after a restart (a new job run is the same thing).
    install
        .auth
        .watch_access_once(&mail, seven + 600)
        .await
        .unwrap();
    install
        .auth
        .watch_access_once(&mail, seven + DAY)
        .await
        .unwrap();
    assert_eq!(mailbox.sent().len(), 1);
    // And the three-day invite's person was never sent one.
    assert!(!mailbox.sent()[0].text.contains("lee@example.com"));
}

#[tokio::test]
async fn without_mail_the_member_is_still_told_once_by_notification() {
    let install = install().await;
    let (robin, _) = member(&install, "Robin", Some(10)).await;
    confirmed_email(&install, robin, "robin@example.com").await;
    let mailbox = Arc::new(Mailbox::default());
    let mail = Mail::new(
        install.db.clone(),
        install.auth.mail_sealer(),
        mailbox.clone(),
    );
    for at in [NOW + 8 * DAY, NOW + 8 * DAY + 600] {
        install.auth.watch_access_once(&mail, at).await.unwrap();
    }
    // One notification, marked warned, and no email: mail isn't set up.
    assert_eq!(
        count(
            &install,
            "SELECT COUNT(*) FROM accounts WHERE access_warned_at IS NOT NULL"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &install,
            "SELECT COUNT(*) FROM notifications WHERE kind = 'access_ends'"
        )
        .await,
        1
    );
    assert!(mailbox.sent().is_empty());
}

// ----- invites ----------------------------------------------------------------

#[tokio::test]
async fn the_invite_stores_its_choice_and_the_join_writes_the_end() {
    let install = install().await;
    for bad in [Some(0_u16), Some(ACCESS_DAYS_MAX + 1), Some(u16::MAX)] {
        assert_eq!(
            install
                .auth
                .make_invite(&install.sam, Vec::new(), 1, 1, bad, home(), NOW)
                .await
                .unwrap(),
            NewInviteOutcome::AccessRefused
        );
    }
    for days in [None, Some(1), Some(30), Some(365), Some(ACCESS_DAYS_MAX)] {
        let made = match install
            .auth
            .make_invite(&install.sam, Vec::new(), 1, 1, days, home(), NOW)
            .await
            .unwrap()
        {
            NewInviteOutcome::Made(made) => made,
            other => panic!("expected an invite, got {other:?}"),
        };
        // The join page can say the length.
        let opened = install
            .auth
            .invite_for_code(&made.code, home(), NOW)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(opened.access_days, days);
        let name = format!("Person{}", days.unwrap_or(0));
        let JoinOutcome::Joined(_) = install
            .auth
            .join_with_invite(&made.code, &name, ROBINS, stranger(), NOW + 100)
            .await
            .unwrap()
        else {
            panic!("expected a join");
        };
        let account = install
            .auth
            .accounts(&install.sam)
            .await
            .unwrap()
            .into_iter()
            .find(|account| account.username == name)
            .unwrap();
        // Counted from joining, not from the link being made.
        assert_eq!(
            account.access_until,
            days.map(|days| NOW + 100 + i64::from(days) * DAY)
        );
    }
    // The waiting list says the length.
    let made = match install
        .auth
        .make_invite(&install.sam, Vec::new(), 1, 2, Some(90), home(), NOW)
        .await
        .unwrap()
    {
        NewInviteOutcome::Made(made) => made,
        other => panic!("expected an invite, got {other:?}"),
    };
    let waiting = install
        .auth
        .waiting_invites(&install.sam, NOW)
        .await
        .unwrap();
    assert_eq!(
        waiting
            .iter()
            .find(|invite| invite.id == made.id)
            .unwrap()
            .access_days,
        Some(90)
    );
    assert_eq!(log_lines(&install, Event::InviteMade).await, 6);
    let entries = install
        .auth
        .activity(&install.sam, None, 100)
        .await
        .unwrap();
    assert!(
        entries
            .iter()
            .any(|entry| entry.after.as_deref() == Some("days: 1, uses: 1, access: 30 days"))
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.after.as_deref() == Some("days: 1, uses: 1, access: no end"))
    );
}

#[tokio::test]
async fn an_admin_made_by_an_invite_path_never_has_an_end() {
    let install = install().await;
    let sam = install
        .auth
        .accounts(&install.sam)
        .await
        .unwrap()
        .into_iter()
        .find(|account| account.username == "Sam")
        .unwrap();
    assert_eq!(sam.access_until, None);
    assert_eq!(sam.locked, None);
}
