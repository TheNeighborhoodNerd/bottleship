//! Accounts, logging in, sessions and two-factor, tested through the same
//! doorway (`bottleship::auth::Auth`) the rest of Bottleship uses.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::IpAddr;

use bottleship::auth::Event;
use bottleship::auth::{
    AccountId, AdminSession, Auth, CODES_BEFORE_EMAIL, CodeOutcome, EmailChange, Exposure,
    FRESH_SIGN_IN_SECONDS, HOME_PER_ACCOUNT, LoggedIn, LoginOutcome, NewAccountOutcome,
    PENDING_LOGIN_SECONDS, PasswordChangeOutcome, PasswordRefused, PasswordResetOutcome,
    RECOVERY_CODE_COUNT, RemovalRefused, RemoveOutcome, ResetOutcome, Role, SESSION_IDLE_SECONDS,
    SESSION_MAX_SECONDS, SecretKey, ServerReset, Session, SetUpConfirm, SetUpStart, TotpSecret,
    TwoStepAdminSession, UserSession, UsernameRefused, home_gets_higher_account_limit, limits,
    temporary_password,
};
use bottleship::config::Config;
use bottleship::db::Db;
use tempfile::TempDir;

const NOW: i64 = 1_800_000_000;
const PASSWORD: &str = "correct horse battery";

fn home() -> IpAddr {
    "192.168.1.20".parse().unwrap()
}

fn elsewhere() -> IpAddr {
    "192.168.1.99".parse().unwrap()
}

/// A different address for each number, for guessing spread over many
/// machines (so no single address reaches its own limit).
fn spread(number: u32) -> IpAddr {
    IpAddr::from([
        192,
        168,
        220 + ((number / 250) as u8),
        (number % 250 + 1) as u8,
    ])
}

struct Install {
    auth: Auth,
    db: Db,
    _folder: TempDir,
}

async fn fresh_install() -> Install {
    let folder = tempfile::tempdir().unwrap();
    let config = Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    Install {
        auth,
        db,
        _folder: folder,
    }
}

/// A fresh install with one admin, "Sam".
async fn install_with_admin() -> Install {
    let install = fresh_install().await;
    let made = install
        .auth
        .create_first_admin("Sam", PASSWORD, NOW)
        .await
        .unwrap();
    assert!(matches!(made, NewAccountOutcome::Created(_)));
    install
}

async fn log_in(auth: &Auth, username: &str, now: i64) -> LoginOutcome {
    auth.start_login(username, PASSWORD, home(), now)
        .await
        .unwrap()
}

async fn logged_in(auth: &Auth, username: &str, now: i64) -> LoggedIn {
    match log_in(auth, username, now).await {
        LoginOutcome::LoggedIn(done) => done,
        other => panic!("expected to be logged in, got {other:?}"),
    }
}

fn admin_of(session: &Session) -> AdminSession {
    match session {
        Session::Admin(admin) => admin.clone(),
        Session::TwoStepAdmin(admin) => admin.as_admin(),
        Session::Member(_) => panic!("expected an admin session"),
    }
}

fn two_step_admin_of(session: &Session) -> TwoStepAdminSession {
    match session {
        Session::TwoStepAdmin(admin) => admin.clone(),
        other => panic!("expected a two-step admin session, got {other:?}"),
    }
}

fn person_of(session: &Session) -> UserSession {
    match session {
        Session::Member(member) => member.clone(),
        other => admin_of(other).as_member(),
    }
}

/// Sets up two-factor for the logged-in person and returns their secret,
/// their upgraded session and their recovery codes.
async fn set_up_two_factor(
    auth: &Auth,
    done: &LoggedIn,
    now: i64,
) -> (TotpSecret, LoggedIn, Vec<String>) {
    let SetUpStart::Started(details) = auth
        .start_second_step(&person_of(&done.session), now)
        .await
        .unwrap()
    else {
        panic!("expected set-up to start");
    };
    let code = details.secret.code_at(now).unwrap();
    match auth
        .confirm_second_step(&done.token, &code, home(), now)
        .await
        .unwrap()
    {
        SetUpConfirm::Done {
            result,
            recovery_codes,
        } => (details.secret, result, recovery_codes),
        other => panic!("expected set-up to finish, got {other:?}"),
    }
}

/// Turning two-factor on ends the account's other sessions (#390), as
/// changing the password does: one opened earlier by someone who knew the
/// password mustn't outlive it.
#[tokio::test]
async fn turning_on_two_factor_signs_out_the_other_browsers() {
    let install = install_with_admin().await;
    let elsewhere = logged_in(&install.auth, "sam", NOW).await;
    let here = logged_in(&install.auth, "sam", NOW).await;
    let (_, upgraded, _) = set_up_two_factor(&install.auth, &here, NOW).await;
    assert!(
        install
            .auth
            .session_for_token(&elsewhere.token, NOW + 1)
            .await
            .unwrap()
            .is_none(),
        "the other browser is signed out"
    );
    assert!(
        install
            .auth
            .session_for_token(&upgraded.token, NOW + 1)
            .await
            .unwrap()
            .is_some(),
        "this one carries on"
    );
}

// ----- first admin ----------------------------------------------------------

#[tokio::test]
async fn a_fresh_install_has_no_accounts_and_no_default_password() {
    let install = fresh_install().await;
    assert!(install.auth.needs_first_admin().await.unwrap());

    for (username, password) in [("admin", "admin"), ("admin", "password"), ("root", "")] {
        let outcome = install
            .auth
            .start_login(username, password, home(), NOW)
            .await
            .unwrap();
        assert_eq!(outcome, LoginOutcome::WrongUsernameOrPassword);
    }
}

#[tokio::test]
async fn the_first_admin_can_be_created_exactly_once() {
    let install = install_with_admin().await;
    assert!(!install.auth.needs_first_admin().await.unwrap());

    let again = install
        .auth
        .create_first_admin("Mallory", "another long password", NOW)
        .await
        .unwrap();
    assert_eq!(again, NewAccountOutcome::AlreadySetUp);
}

#[tokio::test]
async fn weak_passwords_and_odd_usernames_are_refused() {
    let install = fresh_install().await;
    let auth = &install.auth;

    assert_eq!(
        auth.create_first_admin("Sam", "short", NOW).await.unwrap(),
        NewAccountOutcome::PasswordRefused(PasswordRefused::TooShort)
    );
    assert_eq!(
        auth.create_first_admin("  ", PASSWORD, NOW).await.unwrap(),
        NewAccountOutcome::UsernameRefused(UsernameRefused::Empty)
    );
    assert_eq!(
        auth.create_first_admin("sam smith", PASSWORD, NOW)
            .await
            .unwrap(),
        NewAccountOutcome::UsernameRefused(UsernameRefused::SpacesNotAllowed)
    );
    assert_eq!(
        auth.create_first_admin(&"s".repeat(65), PASSWORD, NOW)
            .await
            .unwrap(),
        NewAccountOutcome::UsernameRefused(UsernameRefused::TooLong)
    );
    // None of those attempts used up the one-time set-up.
    assert!(auth.needs_first_admin().await.unwrap());
}

#[tokio::test]
async fn the_password_itself_is_never_stored() {
    let install = install_with_admin().await;
    let stored: String = install
        .db
        .call(|db| db.query_row("SELECT password_hash FROM accounts", [], |row| row.get(0)))
        .await
        .unwrap();
    assert!(stored.starts_with("$argon2id$"));
    assert!(!stored.contains(PASSWORD));
}

// ----- logging in -----------------------------------------------------------

#[tokio::test]
async fn the_right_password_logs_an_admin_in_on_the_home_network() {
    let install = install_with_admin().await;
    let done = logged_in(&install.auth, "Sam", NOW).await;
    assert!(matches!(done.session, Session::Admin(_)));

    let found = install
        .auth
        .session_for_token(&done.token, NOW + 5)
        .await
        .unwrap();
    assert_eq!(found, Some(done.session));
}

#[tokio::test]
async fn usernames_ignore_capitals_and_cannot_be_duplicated() {
    let install = install_with_admin().await;
    let done = logged_in(&install.auth, "  sAM ", NOW).await;

    let duplicate = install
        .auth
        .create_account(
            &admin_of(&done.session),
            "SAM",
            "a different password",
            Role::Member,
            NOW,
        )
        .await
        .unwrap();
    assert_eq!(duplicate, NewAccountOutcome::UsernameTaken);
}

#[tokio::test]
async fn a_wrong_password_and_an_unknown_user_get_the_same_answer() {
    let install = install_with_admin().await;
    let auth = &install.auth;

    let wrong_password = auth
        .start_login("Sam", "not the password", home(), NOW)
        .await
        .unwrap();
    let unknown_user = auth
        .start_login("nobody", PASSWORD, home(), NOW)
        .await
        .unwrap();
    assert_eq!(wrong_password, LoginOutcome::WrongUsernameOrPassword);
    assert_eq!(unknown_user, LoginOutcome::WrongUsernameOrPassword);
}

#[tokio::test]
async fn the_session_token_is_not_stored_in_the_database() {
    let install = install_with_admin().await;
    let done = logged_in(&install.auth, "Sam", NOW).await;

    let token = done.token.clone();
    let stored: Vec<u8> = install
        .db
        .call(|db| db.query_row("SELECT token_hash FROM sessions", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_ne!(stored, token.as_bytes());
    assert_eq!(stored.len(), 32);

    // A made-up or altered token opens nothing.
    let mut altered = token;
    altered.pop();
    altered.push('x');
    for bad in [altered.as_str(), "", "not a token"] {
        assert_eq!(
            install.auth.session_for_token(bad, NOW).await.unwrap(),
            None
        );
    }
}

// ----- guessing limits ------------------------------------------------------

#[tokio::test]
async fn five_wrong_tries_stop_that_address_but_not_the_real_owner_elsewhere() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let limit = limits().per_address;
    assert_eq!(
        limit.tries, 5,
        "the rule: 5 wrong guesses bans that address"
    );

    for attempt in 0..limit.tries {
        let outcome = auth
            .start_login(
                "Sam",
                "a wrong password",
                elsewhere(),
                NOW + i64::from(attempt),
            )
            .await
            .unwrap();
        assert_eq!(outcome, LoginOutcome::WrongUsernameOrPassword);
    }

    // That address is stopped, even with the right password...
    let blocked = auth
        .start_login("Sam", PASSWORD, elsewhere(), NOW + 60)
        .await
        .unwrap();
    assert!(matches!(blocked, LoginOutcome::TooManyTries { wait_seconds } if wait_seconds > 0));

    // ...but Sam, at home, is not locked out by someone else's guessing.
    assert!(matches!(
        log_in(auth, "Sam", NOW + 60).await,
        LoginOutcome::LoggedIn(_)
    ));

    // Once the wait is over, that address may try again.
    let later = NOW + limit.within_seconds + 60;
    assert!(matches!(
        auth.start_login("Sam", PASSWORD, elsewhere(), later)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn guessing_one_account_from_many_addresses_hits_the_backstop() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let limit = limits().per_account;

    for attempt in 0..limit.tries {
        let outcome = auth
            .start_login("Sam", "a wrong password", spread(attempt), NOW)
            .await
            .unwrap();
        assert_eq!(outcome, LoginOutcome::WrongUsernameOrPassword);
    }
    let blocked = auth
        .start_login("Sam", PASSWORD, spread(limit.tries + 1), NOW + 1)
        .await
        .unwrap();
    assert!(
        matches!(blocked, LoginOutcome::AccountBlocked { .. }),
        "{blocked:?}"
    );
}

/// Guesses sent all at once must be counted before any of them is checked,
/// or one burst gets far more than the allowed five tries.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_burst_of_guesses_at_once_still_gets_only_five_tries() {
    let install = install_with_admin().await;
    let allowed = limits().per_address.tries as usize;

    let mut guesses = tokio::task::JoinSet::new();
    for number in 0..40 {
        let auth = install.auth.clone();
        guesses.spawn(async move {
            auth.start_login("Sam", &format!("wrong guess {number}"), elsewhere(), NOW)
                .await
                .unwrap()
        });
    }
    let mut checked = 0;
    while let Some(outcome) = guesses.join_next().await {
        if outcome.unwrap() == LoginOutcome::WrongUsernameOrPassword {
            checked += 1;
        }
    }
    assert_eq!(
        checked, allowed,
        "only the allowed number of guesses may be checked"
    );
}

/// The same for a name that has no account: it must not get a free burst.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_burst_of_guesses_at_a_made_up_name_still_gets_only_five_tries() {
    let install = install_with_admin().await;
    let allowed = limits().per_address.tries as usize;

    let mut guesses = tokio::task::JoinSet::new();
    for number in 0..40 {
        let auth = install.auth.clone();
        guesses.spawn(async move {
            auth.start_login("Ghost", &format!("wrong guess {number}"), elsewhere(), NOW)
                .await
                .unwrap()
        });
    }
    let mut checked = 0;
    while let Some(outcome) = guesses.join_next().await {
        if outcome.unwrap() == LoginOutcome::WrongUsernameOrPassword {
            checked += 1;
        }
    }
    assert_eq!(checked, allowed);
}

/// A correct password must not leave a mark against its own address, or five
/// good sign-ins in a row would lock the household out.
#[tokio::test]
async fn correct_sign_ins_leave_no_mark_against_the_address() {
    let install = install_with_admin().await;
    for attempt in 0..8 {
        let outcome = install
            .auth
            .start_login("Sam", PASSWORD, elsewhere(), NOW + attempt)
            .await
            .unwrap();
        assert!(
            matches!(
                outcome,
                LoginOutcome::LoggedIn(_)
                    | LoginOutcome::SetUpNeeded { .. }
                    | LoginOutcome::CodeNeeded { .. }
            ),
            "sign-in {attempt} was refused: {outcome:?}"
        );
    }
}

/// Issue #35: many right passwords at the same moment from one address (a
/// household behind one router, a mobile network) must all get in. A try is
/// counted as wrong until its password is checked, so tries waiting in the
/// queue for a hashing place used to count too, and the sixth was refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_right_passwords_at_once_from_one_address_all_get_in() {
    let install = install_with_admin().await;
    let at_once = limits().per_address.tries as usize * 3;

    let mut sign_ins = tokio::task::JoinSet::new();
    for _ in 0..at_once {
        let auth = install.auth.clone();
        sign_ins.spawn(async move { auth.start_login("Sam", PASSWORD, elsewhere(), NOW).await });
    }
    let mut refused = Vec::new();
    while let Some(outcome) = sign_ins.join_next().await {
        let outcome = outcome.unwrap().unwrap();
        if !matches!(
            outcome,
            LoginOutcome::LoggedIn(_)
                | LoginOutcome::SetUpNeeded { .. }
                | LoginOutcome::CodeNeeded { .. }
        ) {
            refused.push(outcome);
        }
    }
    assert!(
        refused.is_empty(),
        "{} of {at_once} were refused: {refused:?}",
        refused.len()
    );
}

/// Right passwords waiting their turn must not open a gap for guesses: with a
/// burst of right ones and wrong ones mixed from one address, still no more
/// than the allowed number of wrong ones are checked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn right_passwords_in_a_burst_do_not_let_extra_guesses_through() {
    let install = install_with_admin().await;
    let allowed = limits().per_address.tries as usize;

    let mut tries = tokio::task::JoinSet::new();
    for number in 0..40 {
        let auth = install.auth.clone();
        tries.spawn(async move {
            let typed = if number % 2 == 0 {
                PASSWORD.to_string()
            } else {
                format!("wrong guess {number}")
            };
            let wrong = typed != PASSWORD;
            (
                wrong,
                auth.start_login("Sam", &typed, elsewhere(), NOW)
                    .await
                    .unwrap(),
            )
        });
    }
    let mut wrong_checked = 0;
    while let Some(done) = tries.join_next().await {
        let (wrong, outcome) = done.unwrap();
        if wrong && outcome == LoginOutcome::WrongUsernameOrPassword {
            wrong_checked += 1;
        }
    }
    assert!(
        wrong_checked <= allowed,
        "{wrong_checked} wrong guesses were checked, more than the {allowed} allowed"
    );
}

/// Account numbers can be used again after the newest account is deleted,
/// so a deleted account's wrong tries must go with it, or a new account
/// could start out locked.
#[tokio::test]
async fn a_new_account_does_not_inherit_a_deleted_accounts_wrong_tries() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let sam = admin_of(&logged_in(auth, "Sam", NOW).await.session);
    let NewAccountOutcome::Created(robin) = auth
        .create_account(&sam, "Robin", PASSWORD, Role::Member, NOW)
        .await
        .unwrap()
    else {
        panic!("expected Robin to be made");
    };
    let limit = limits().per_account;
    for number in 0..limit.tries {
        auth.start_login("Robin", "a wrong password", spread(number), NOW + 1)
            .await
            .unwrap();
    }
    assert!(matches!(
        auth.start_login("Robin", PASSWORD, home(), NOW + 2)
            .await
            .unwrap(),
        LoginOutcome::AccountBlocked { .. }
    ));
    auth.delete_account(&sam, robin, home(), NOW + 3)
        .await
        .unwrap();

    let NewAccountOutcome::Created(alex) = auth
        .create_account(&sam, "Alex", PASSWORD, Role::Member, NOW + 4)
        .await
        .unwrap()
    else {
        panic!("expected Alex to be made");
    };
    assert_eq!(
        alex, robin,
        "the number is used again (what makes this matter)"
    );
    let outcome = auth
        .start_login("Alex", PASSWORD, home(), NOW + 5)
        .await
        .unwrap();
    assert!(
        !matches!(outcome, LoginOutcome::TooManyTries { .. }),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn one_address_guessing_at_many_usernames_is_blocked_too() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let limit = limits().per_address;

    for attempt in 0..limit.tries {
        let name = format!("guess{attempt}");
        let outcome = auth
            .start_login(&name, "a wrong password", elsewhere(), NOW)
            .await
            .unwrap();
        assert_eq!(outcome, LoginOutcome::WrongUsernameOrPassword);
    }
    let blocked = auth
        .start_login("Sam", PASSWORD, elsewhere(), NOW + 1)
        .await
        .unwrap();
    assert!(matches!(blocked, LoginOutcome::TooManyTries { .. }));

    // Other addresses are not affected.
    assert!(matches!(
        log_in(auth, "Sam", NOW + 1).await,
        LoginOutcome::LoggedIn(_)
    ));
}

// ----- two-factor -----------------------------------------------------------

/// The new session from finishing two-factor set-up keeps the old one's times
/// (#127 review): set-up must not give a fresh "just signed in" window, or let
/// a session live past its maximum by setting up two-factor again.
#[tokio::test]
async fn setting_up_two_factor_keeps_the_sessions_times() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    let times = || async {
        install
            .db
            .call(|db| {
                db.query_row("SELECT created_at, expires_at FROM sessions", [], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
                })
            })
            .await
            .unwrap()
    };
    let before = times().await;
    assert_eq!(before, (NOW, NOW + SESSION_MAX_SECONDS));

    let later = NOW + FRESH_SIGN_IN_SECONDS + 60;
    let (_, upgraded, _) = set_up_two_factor(auth, &done, later).await;
    assert_ne!(upgraded.token, done.token);
    assert_eq!(
        times().await,
        before,
        "set-up must not restart the session's clock"
    );
}

#[tokio::test]
async fn setting_up_two_factor_needs_a_correct_first_code() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;

    let SetUpStart::Started(details) = auth
        .start_second_step(&person_of(&done.session), NOW)
        .await
        .unwrap()
    else {
        panic!("expected set-up to start");
    };
    assert_eq!(details.username, "Sam");

    let wrong = auth
        .confirm_second_step(&done.token, "000000", home(), NOW)
        .await
        .unwrap();
    // (One time in a million "000000" is the real code; then this test is wrong, not Bottleship.)
    assert_eq!(wrong, SetUpConfirm::WrongCode);

    // Until a right code arrives, two-factor is not on: a login needs no code.
    assert!(matches!(
        log_in(auth, "Sam", NOW).await,
        LoginOutcome::LoggedIn(_)
    ));

    let code = details.secret.code_at(NOW).unwrap();
    let SetUpConfirm::Done {
        result,
        recovery_codes,
    } = auth
        .confirm_second_step(&done.token, &code, home(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected set-up to finish");
    };
    assert!(matches!(result.session, Session::TwoStepAdmin(_)));
    assert_eq!(recovery_codes.len(), RECOVERY_CODE_COUNT);
    assert_ne!(result.token, done.token);

    // The old session token is invalidated and replaced by the rotated token.
    assert!(
        auth.session_for_token(&done.token, NOW)
            .await
            .unwrap()
            .is_none()
    );
    let found = auth.session_for_token(&result.token, NOW).await.unwrap();
    assert!(matches!(found, Some(Session::TwoStepAdmin(_))));

    // And a second set-up can't be started over the top of it.
    assert_eq!(
        auth.start_second_step(&person_of(&done.session), NOW)
            .await
            .unwrap(),
        SetUpStart::AlreadySetUp
    );
}

#[tokio::test]
async fn unconfirmed_two_factor_setup_expires_and_cannot_be_resumed_or_confirmed() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    let person = person_of(&done.session);

    let SetUpStart::Started(details) = auth.start_second_step(&person, NOW).await.unwrap() else {
        panic!("expected set-up to start");
    };
    assert!(
        auth.second_step_in_progress(&person, NOW)
            .await
            .unwrap()
            .is_some()
    );

    let expired = NOW + bottleship::auth::PENDING_LOGIN_SECONDS;
    assert!(
        auth.second_step_in_progress(&person, expired)
            .await
            .unwrap()
            .is_none()
    );
    let code = details.secret.code_at(expired).unwrap();
    assert_eq!(
        auth.confirm_second_step(&done.token, &code, home(), expired)
            .await
            .unwrap(),
        SetUpConfirm::NothingToConfirm
    );

    // `forget_old_rows` removes expired unconfirmed rows from `second_steps`.
    let remaining: i64 = install
        .db
        .call(move |db| {
            bottleship::auth::forget_old_rows(db, expired)?;
            db.query_row("SELECT count(*) FROM second_steps", [], |row| row.get(0))
        })
        .await
        .unwrap();
    assert_eq!(remaining, 0);
}

#[tokio::test]
async fn the_two_factor_secret_is_sealed_in_the_database() {
    let install = install_with_admin().await;
    let done = logged_in(&install.auth, "Sam", NOW).await;
    let (secret, _, recovery_codes) = set_up_two_factor(&install.auth, &done, NOW).await;

    let sealed: Vec<u8> = install
        .db
        .call(|db| {
            db.query_row("SELECT secret_sealed FROM second_steps", [], |row| {
                row.get(0)
            })
        })
        .await
        .unwrap();
    let raw = secret.as_bytes();
    assert!(!sealed.windows(raw.len()).any(|window| window == raw));

    let first_code = recovery_codes[0].clone();
    let stored_codes: Vec<Vec<u8>> = install
        .db
        .call(|db| {
            db.prepare("SELECT code_hash FROM recovery_codes")?
                .query_map([], |row| row.get(0))?
                .collect()
        })
        .await
        .unwrap();
    assert_eq!(stored_codes.len(), RECOVERY_CODE_COUNT);
    assert!(
        stored_codes
            .iter()
            .all(|stored| stored != first_code.as_bytes())
    );
}

#[tokio::test]
async fn with_two_factor_on_a_login_needs_the_code() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    let (secret, _, _) = set_up_two_factor(auth, &done, NOW).await;

    let later = NOW + 300;
    let LoginOutcome::CodeNeeded { pending } = log_in(auth, "Sam", later).await else {
        panic!("expected to be asked for a code");
    };

    // The half-finished login is not a session.
    assert_eq!(auth.session_for_token(&pending, later).await.unwrap(), None);

    assert_eq!(
        auth.finish_login_with_code(&pending, "000000", home(), later)
            .await
            .unwrap(),
        CodeOutcome::WrongCode
    );

    let code = secret.code_at(later).unwrap();
    let CodeOutcome::LoggedIn(second) = auth
        .finish_login_with_code(&pending, &code, home(), later)
        .await
        .unwrap()
    else {
        panic!("expected the code to finish the login");
    };
    assert!(matches!(second.session, Session::TwoStepAdmin(_)));

    // The half-finished login is used up.
    assert_eq!(
        auth.finish_login_with_code(&pending, &code, home(), later)
            .await
            .unwrap(),
        CodeOutcome::Expired
    );
}

#[tokio::test]
async fn a_code_that_was_already_used_is_refused() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    let (secret, _, _) = set_up_two_factor(auth, &done, NOW).await;

    // The code that confirmed set-up can't also be used to log in.
    let LoginOutcome::CodeNeeded { pending } = log_in(auth, "Sam", NOW).await else {
        panic!("expected to be asked for a code");
    };
    let used = secret.code_at(NOW).unwrap();
    assert_eq!(
        auth.finish_login_with_code(&pending, &used, home(), NOW)
            .await
            .unwrap(),
        CodeOutcome::WrongCode
    );
}

#[tokio::test]
async fn a_half_finished_login_expires() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    let (secret, _, _) = set_up_two_factor(auth, &done, NOW).await;

    let start = NOW + 300;
    let LoginOutcome::CodeNeeded { pending } = log_in(auth, "Sam", start).await else {
        panic!("expected to be asked for a code");
    };
    let too_late = start + PENDING_LOGIN_SECONDS;
    let code = secret.code_at(too_late).unwrap();
    assert_eq!(
        auth.finish_login_with_code(&pending, &code, home(), too_late)
            .await
            .unwrap(),
        CodeOutcome::Expired
    );
}

#[tokio::test]
async fn wrong_codes_are_counted_and_blocked_like_wrong_passwords() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    let (secret, _, _) = set_up_two_factor(auth, &done, NOW).await;

    let later = NOW + 300;
    let LoginOutcome::CodeNeeded { pending } = log_in(auth, "Sam", later).await else {
        panic!("expected to be asked for a code");
    };
    for _ in 0..limits().per_address.tries {
        // (The third also tells the owner, #498: the answer is the same.)
        assert!(matches!(
            auth.finish_login_with_code(&pending, "000000", home(), later)
                .await
                .unwrap(),
            CodeOutcome::WrongCode | CodeOutcome::WrongCodeLimitReached { .. }
        ));
    }
    // Now even the right code is refused until the wait is over.
    let code = secret.code_at(later).unwrap();
    assert!(matches!(
        auth.finish_login_with_code(&pending, &code, home(), later)
            .await
            .unwrap(),
        CodeOutcome::TooManyTries { .. }
    ));
}

#[tokio::test]
async fn a_recovery_code_works_once_in_place_of_an_app_code() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    let (_, _, recovery_codes) = set_up_two_factor(auth, &done, NOW).await;

    let later = NOW + 300;
    let LoginOutcome::CodeNeeded { pending } = log_in(auth, "Sam", later).await else {
        panic!("expected to be asked for a code");
    };
    // Typed in lower case with spaces: still accepted.
    let typed = recovery_codes[0].to_lowercase().replace('-', " ");
    let outcome = auth
        .finish_login_with_code(&pending, &typed, home(), later)
        .await
        .unwrap();
    assert!(matches!(
        outcome,
        CodeOutcome::LoggedIn(LoggedIn {
            session: Session::TwoStepAdmin(_),
            ..
        })
    ));

    // The same recovery code a second time: refused.
    let LoginOutcome::CodeNeeded { pending } = log_in(auth, "Sam", later).await else {
        panic!("expected to be asked for a code");
    };
    assert_eq!(
        auth.finish_login_with_code(&pending, &recovery_codes[0], home(), later)
            .await
            .unwrap(),
        CodeOutcome::WrongCode
    );
    // A different one still works.
    assert!(matches!(
        auth.finish_login_with_code(&pending, &recovery_codes[1], home(), later)
            .await
            .unwrap(),
        CodeOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn removing_two_factor_needs_the_password_again() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    let (_, upgraded, _) = set_up_two_factor(auth, &done, NOW).await;
    let who = person_of(&upgraded.session);

    assert_eq!(
        auth.remove_second_step(&who, "not the password", home(), NOW)
            .await
            .unwrap(),
        RemoveOutcome::WrongPassword
    );
    assert_eq!(
        auth.remove_second_step(&who, PASSWORD, home(), NOW)
            .await
            .unwrap(),
        RemoveOutcome::Removed
    );
    assert_eq!(
        auth.remove_second_step(&who, PASSWORD, home(), NOW)
            .await
            .unwrap(),
        RemoveOutcome::NotSetUp
    );

    // The browser's session drops back to the ordinary admin kind, and a new
    // login needs no code.
    assert!(matches!(
        auth.session_for_token(&upgraded.token, NOW).await.unwrap(),
        Some(Session::Admin(_))
    ));
    assert!(matches!(
        log_in(auth, "Sam", NOW).await,
        LoginOutcome::LoggedIn(_)
    ));
}

// ----- going online ---------------------------------------------------------

#[tokio::test]
async fn bottleship_cannot_go_online_while_any_admin_lacks_two_factor() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    let (_, upgraded, _) = set_up_two_factor(auth, &done, NOW).await;
    let sam = two_step_admin_of(&upgraded.session);

    let NewAccountOutcome::Created(second_admin) = auth
        .create_account(&sam.as_admin(), "Alex", PASSWORD, Role::Admin, NOW)
        .await
        .unwrap()
    else {
        panic!("expected the second admin to be created");
    };
    // A member without two-factor doesn't count.
    auth.create_account(&sam.as_admin(), "Robin", PASSWORD, Role::Member, NOW)
        .await
        .unwrap();

    assert_eq!(
        auth.go_online(&sam, "example.com", "192.168.1.20".parse().unwrap(), 0)
            .await
            .unwrap(),
        Err(vec![second_admin])
    );
    assert_eq!(auth.exposure().await.unwrap(), Exposure::HomeNetworkOnly);

    let alex = logged_in(auth, "Alex", NOW).await;
    set_up_two_factor(auth, &alex, NOW).await;

    assert_eq!(
        auth.go_online(&sam, "example.com", "192.168.1.20".parse().unwrap(), 0)
            .await
            .unwrap(),
        Ok(())
    );
    assert_eq!(auth.exposure().await.unwrap(), Exposure::Online);
}

#[tokio::test]
async fn once_online_a_new_admin_must_set_up_two_factor_to_get_in() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    let (_, upgraded, _) = set_up_two_factor(auth, &done, NOW).await;
    let sam = two_step_admin_of(&upgraded.session);
    assert_eq!(
        auth.go_online(&sam, "example.com", "192.168.1.20".parse().unwrap(), 0)
            .await
            .unwrap(),
        Ok(())
    );

    auth.create_account(&sam.as_admin(), "Alex", PASSWORD, Role::Admin, NOW)
        .await
        .unwrap();

    let LoginOutcome::SetUpNeeded { pending } = log_in(auth, "Alex", NOW).await else {
        panic!("expected to be stopped at two-factor set-up");
    };
    // Stopped means stopped: no session, and the code step won't take it.
    assert_eq!(auth.session_for_token(&pending, NOW).await.unwrap(), None);
    assert_eq!(
        auth.finish_login_with_code(&pending, "000000", home(), NOW)
            .await
            .unwrap(),
        CodeOutcome::Expired
    );

    let SetUpStart::Started(details) = auth
        .start_second_step_at_login(&pending, NOW)
        .await
        .unwrap()
    else {
        panic!("expected set-up to start");
    };
    let code = details.secret.code_at(NOW).unwrap();
    let SetUpConfirm::Done {
        result,
        recovery_codes,
    } = auth
        .confirm_second_step_at_login(&pending, &code, home(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected set-up to finish the login");
    };
    assert!(matches!(result.session, Session::TwoStepAdmin(_)));
    assert_eq!(recovery_codes.len(), RECOVERY_CODE_COUNT);

    // A member is still let in with a password while online.
    auth.create_account(&sam.as_admin(), "Robin", PASSWORD, Role::Member, NOW)
        .await
        .unwrap();
    assert!(matches!(
        log_in(auth, "Robin", NOW).await,
        LoginOutcome::LoggedIn(LoggedIn {
            session: Session::Member(_),
            ..
        })
    ));
}

#[tokio::test]
async fn going_online_ends_password_only_admin_sessions() {
    let install = install_with_admin().await;
    let auth = &install.auth;

    // Two browsers: one logs in with a password only, then two-factor is set
    // up from the other.
    let password_only = logged_in(auth, "Sam", NOW).await;
    let other = logged_in(auth, "Sam", NOW).await;
    let (_, upgraded, _) = set_up_two_factor(auth, &other, NOW).await;

    // Turning two-factor on already ended it (#390); going online ends any
    // other password-only admin session too.
    assert_eq!(
        auth.session_for_token(&password_only.token, NOW)
            .await
            .unwrap(),
        None
    );

    assert_eq!(
        auth.go_online(
            &two_step_admin_of(&upgraded.session),
            "example.com",
            "192.168.1.20".parse().unwrap(),
            0
        )
        .await
        .unwrap(),
        Ok(())
    );

    assert_eq!(
        auth.session_for_token(&password_only.token, NOW)
            .await
            .unwrap(),
        None
    );
    assert!(matches!(
        auth.session_for_token(&upgraded.token, NOW).await.unwrap(),
        Some(Session::TwoStepAdmin(_))
    ));
}

#[tokio::test]
async fn an_admin_cannot_remove_two_factor_while_bottleship_is_online() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    let (_, upgraded, _) = set_up_two_factor(auth, &done, NOW).await;
    let sam = two_step_admin_of(&upgraded.session);
    let who = person_of(&upgraded.session);

    assert_eq!(
        auth.go_online(&sam, "example.com", "192.168.1.20".parse().unwrap(), 0)
            .await
            .unwrap(),
        Ok(())
    );
    assert_eq!(
        auth.remove_second_step(&who, PASSWORD, home(), NOW)
            .await
            .unwrap(),
        RemoveOutcome::Refused(RemovalRefused::SwitchOffOnlineFeaturesFirst)
    );

    auth.go_home_network_only(&sam, "192.168.1.20".parse().unwrap(), 0)
        .await
        .unwrap();
    assert_eq!(
        auth.remove_second_step(&who, PASSWORD, home(), NOW)
            .await
            .unwrap(),
        RemoveOutcome::Removed
    );
}

// ----- the server-only reset ------------------------------------------------

#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test stands in for the command line"
)]
async fn the_server_reset_removes_two_factor_and_logs_the_person_out() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    set_up_two_factor(auth, &done, NOW).await;

    assert_eq!(
        auth.reset_second_step_from_server_shell("nobody", NOW)
            .await
            .unwrap(),
        ResetOutcome::NoSuchAccount
    );
    assert_eq!(
        auth.reset_second_step_from_server_shell("sam", NOW)
            .await
            .unwrap(),
        ResetOutcome::Reset { tell: None }
    );
    assert_eq!(
        auth.reset_second_step_from_server_shell("sam", NOW)
            .await
            .unwrap(),
        ResetOutcome::NotSetUp
    );

    assert_eq!(
        auth.session_for_token(&done.token, NOW).await.unwrap(),
        None
    );
    // The password still works, and no code is asked for.
    assert!(matches!(
        log_in(auth, "Sam", NOW).await,
        LoginOutcome::LoggedIn(_)
    ));
}

// ----- sessions -------------------------------------------------------------

#[tokio::test]
async fn logging_out_one_browser_leaves_the_others() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let laptop = logged_in(auth, "Sam", NOW).await;
    let phone = logged_in(auth, "Sam", NOW + 1).await;

    auth.log_out(&laptop.token).await.unwrap();
    assert_eq!(
        auth.session_for_token(&laptop.token, NOW + 2)
            .await
            .unwrap(),
        None
    );
    assert!(
        auth.session_for_token(&phone.token, NOW + 2)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn a_person_can_list_and_end_their_own_sessions_only() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let sam_laptop = logged_in(auth, "Sam", NOW).await;
    let sam_phone = logged_in(auth, "Sam", NOW + 1).await;
    auth.create_account(
        &admin_of(&sam_laptop.session),
        "Robin",
        PASSWORD,
        Role::Member,
        NOW,
    )
    .await
    .unwrap();
    let robin = logged_in(auth, "Robin", NOW + 2).await;

    let sam = person_of(&sam_laptop.session);
    let sams = auth.sessions_of(&sam, NOW + 3).await.unwrap();
    assert_eq!(sams.len(), 2);

    // Robin can't end one of Sam's sessions by guessing its number.
    let robin_person = person_of(&robin.session);
    assert!(
        !auth
            .log_out_one(&robin_person, sams[0].id, home(), NOW)
            .await
            .unwrap()
    );
    assert_eq!(auth.sessions_of(&sam, NOW + 3).await.unwrap().len(), 2);

    // Sam can. The list is newest first, so this ends the phone's session.
    assert!(
        auth.log_out_one(&sam, sams[0].id, home(), NOW)
            .await
            .unwrap()
    );
    assert_eq!(
        auth.session_for_token(&sam_phone.token, NOW + 3)
            .await
            .unwrap(),
        None
    );
    assert!(
        auth.session_for_token(&sam_laptop.token, NOW + 3)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn logging_out_everywhere_ends_every_session_of_that_person() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let laptop = logged_in(auth, "Sam", NOW).await;
    let phone = logged_in(auth, "Sam", NOW).await;
    auth.create_account(
        &admin_of(&laptop.session),
        "Robin",
        PASSWORD,
        Role::Member,
        NOW,
    )
    .await
    .unwrap();
    let robin = logged_in(auth, "Robin", NOW).await;

    auth.log_out_everywhere(&person_of(&laptop.session), home(), NOW)
        .await
        .unwrap();
    for token in [&laptop.token, &phone.token] {
        assert_eq!(auth.session_for_token(token, NOW).await.unwrap(), None);
    }
    assert!(
        auth.session_for_token(&robin.token, NOW)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn a_session_ends_when_unused_too_long_or_simply_too_old() {
    let install = install_with_admin().await;
    let auth = &install.auth;

    let unused = logged_in(auth, "Sam", NOW).await;
    assert!(
        auth.session_for_token(&unused.token, NOW + SESSION_IDLE_SECONDS - 1)
            .await
            .unwrap()
            .is_some()
    );
    // That visit counted as use, so the idle clock started again.
    assert!(
        auth.session_for_token(&unused.token, NOW + SESSION_IDLE_SECONDS + 100)
            .await
            .unwrap()
            .is_some()
    );
    // But with no visits for the whole idle time, it ends.
    let much_later = NOW + 3 * SESSION_IDLE_SECONDS;
    assert_eq!(
        auth.session_for_token(&unused.token, much_later)
            .await
            .unwrap(),
        None
    );

    // A session used every day still ends at its maximum age.
    let busy = logged_in(auth, "Sam", NOW).await;
    let day = 24 * 60 * 60;
    let mut now = NOW;
    while now + day < NOW + SESSION_MAX_SECONDS {
        now += day;
        assert!(
            auth.session_for_token(&busy.token, now)
                .await
                .unwrap()
                .is_some()
        );
    }
    assert_eq!(
        auth.session_for_token(&busy.token, NOW + SESSION_MAX_SECONDS)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn an_account_number_alone_proves_nothing() {
    // `AccountId` can be made by anyone; it must not unlock anything here.
    let install = install_with_admin().await;
    let _ = AccountId::new(1);
    assert_eq!(
        install.auth.session_for_token("1", NOW).await.unwrap(),
        None
    );
}

// ----- review fixes ---------------------------------------------------------

#[tokio::test]
async fn a_made_up_name_is_blocked_after_the_same_tries_as_a_real_one() {
    // If only real accounts were blocked, six wrong tries would show whether
    // a name exists.
    let install = install_with_admin().await;
    let answer_after_five_wrong = |name: &'static str, from: IpAddr| {
        let auth = install.auth.clone();
        async move {
            for _ in 0..5 {
                let outcome = auth.start_login(name, "wrong password!", from, NOW).await;
                assert_eq!(outcome.unwrap(), LoginOutcome::WrongUsernameOrPassword);
            }
            auth.start_login(name, "wrong password!", from, NOW)
                .await
                .unwrap()
        }
    };
    // From one address, both stop after five (the address rule).
    let real = answer_after_five_wrong("Sam", home()).await;
    let made_up = answer_after_five_wrong("Ghost", elsewhere()).await;
    assert!(
        matches!(real, LoginOutcome::TooManyTries { .. }),
        "{real:?}"
    );
    assert!(
        matches!(made_up, LoginOutcome::TooManyTries { .. }),
        "{made_up:?}"
    );

    // Spread over many addresses, both reach the account backstop after the
    // same number of tries, so the answer never shows which names exist.
    let mut allowed = Vec::new();
    for (name, offset) in [("Sam", 0), ("GHOST", 1000)] {
        let mut wrong = 0;
        loop {
            let outcome = install
                .auth
                .start_login(name, "wrong password!", spread(offset + wrong), NOW)
                .await
                .unwrap();
            match outcome {
                LoginOutcome::WrongUsernameOrPassword => wrong += 1,
                LoginOutcome::AccountBlocked { .. } => break,
                other => panic!("{name}: {other:?}"),
            }
            assert!(wrong <= limits().per_account.tries, "{name} never stopped");
        }
        allowed.push(wrong);
    }
    assert_eq!(allowed[0], allowed[1], "real and made-up names differ");
}

#[tokio::test]
async fn many_logins_at_once_all_get_answered() {
    // Hashing is limited to a few at a time; the rest wait their turn.
    let install = install_with_admin().await;
    let mut tasks = Vec::new();
    for number in 0..9 {
        let auth = install.auth.clone();
        tasks.push(tokio::spawn(async move {
            auth.start_login(
                &format!("nobody{number}"),
                "wrong password!",
                format!("192.168.1.{}", 100 + number).parse().unwrap(),
                NOW,
            )
            .await
            .unwrap()
        }));
    }
    for task in tasks {
        assert_eq!(task.await.unwrap(), LoginOutcome::WrongUsernameOrPassword);
    }
}

#[tokio::test]
#[expect(clippy::disallowed_methods, reason = "testing the server-only command")]
async fn the_server_command_lifts_a_block_that_caught_the_admin_too() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    for attempt in 0..limits().per_address.tries {
        auth.start_login("Sam", "a wrong password", home(), NOW + i64::from(attempt))
            .await
            .unwrap();
    }
    assert!(matches!(
        log_in(auth, "Sam", NOW + 10).await,
        LoginOutcome::TooManyTries { .. }
    ));
    assert_eq!(
        auth.unblock_from_server_shell(Some(home()), NOW + 11)
            .await
            .unwrap(),
        1
    );
    assert!(matches!(
        log_in(auth, "Sam", NOW + 12).await,
        LoginOutcome::LoggedIn(_)
    ));
    assert_eq!(
        auth.unblock_from_server_shell(None, NOW + 13)
            .await
            .unwrap(),
        0
    );
}

/// One wrong try is not a block: unblocking an address that can still sign
/// in says so, and writes no "unblocked" line in the activity log.
#[tokio::test]
#[expect(clippy::disallowed_methods, reason = "testing the server-only command")]
async fn an_address_that_was_not_blocked_is_not_reported_as_unblocked() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let sam = admin_of(&logged_in(auth, "Sam", NOW).await.session);
    auth.start_login("Sam", "a wrong password", elsewhere(), NOW + 1)
        .await
        .unwrap();
    assert!(
        !auth
            .unblock_address(&sam, elsewhere(), home(), NOW + 2)
            .await
            .unwrap(),
        "one wrong try is not a block"
    );
    assert_eq!(
        auth.unblock_from_server_shell(None, NOW + 3).await.unwrap(),
        0,
        "nothing was blocked"
    );
    assert_eq!(
        auth.unblock_from_server_shell(Some(elsewhere()), NOW + 4)
            .await
            .unwrap(),
        0
    );
}

// ----- an admin gives someone a new password (step 15) --------------------

/// Sam (the Admin), and an account `name` made by Sam with `role`. Returns
/// Sam's admin session and the new account's id.
async fn with_account(install: &Install, name: &str, role: Role) -> (AdminSession, AccountId) {
    let sam = admin_of(&logged_in(&install.auth, "Sam", NOW).await.session);
    let NewAccountOutcome::Created(id) = install
        .auth
        .create_account(&sam, name, PASSWORD, role, NOW)
        .await
        .unwrap()
    else {
        panic!("expected {name} to be made");
    };
    (sam, id)
}

fn temporary_of(outcome: PasswordResetOutcome) -> String {
    match outcome {
        PasswordResetOutcome::Done { temporary } => temporary,
        other => panic!("expected a new password, got {other:?}"),
    }
}

#[tokio::test]
async fn an_admin_gives_a_member_a_new_password() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let (sam, robin) = with_account(&install, "Robin", Role::Member).await;
    let robins_browser = logged_in(auth, "Robin", NOW).await;

    let temporary = temporary_of(
        auth.reset_password(&sam, robin, home(), NOW + 1)
            .await
            .unwrap(),
    );
    assert_eq!(temporary.chars().count(), 20);

    // Signed out everywhere.
    assert_eq!(
        auth.session_for_token(&robins_browser.token, NOW + 2)
            .await
            .unwrap(),
        None
    );
    // The old password is gone, the new one works, and must be changed.
    assert!(matches!(
        log_in(auth, "Robin", NOW + 3).await,
        LoginOutcome::WrongUsernameOrPassword
    ));
    assert!(matches!(
        auth.start_login("Robin", &temporary, home(), NOW + 4)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
    assert!(auth.must_change_password(robin).await.unwrap());

    let log = auth.activity(&sam, None, 50).await.unwrap();
    let entry = log
        .iter()
        .find(|entry| entry.event == Some(Event::PasswordReset))
        .expect("a PasswordReset entry");
    assert_eq!(entry.actor_name.as_deref(), Some("Sam"));
    assert_eq!(entry.subject.as_deref(), Some("Robin"));
    assert!(
        log.iter()
            .all(|entry| ![&entry.subject, &entry.before, &entry.after]
                .iter()
                .any(|field| field.as_deref() == Some(temporary.as_str()))),
        "the new password must never be written to the log"
    );
}

#[tokio::test]
async fn a_co_admin_cant_give_the_admin_a_new_password() {
    // 2026-11-15: nobody may affect an account ranked above theirs. The
    // Admin's password is reset only on the server (`bottleship reset-password`).
    let install = install_with_admin().await;
    let auth = &install.auth;
    let (_, _) = with_account(&install, "Kit", Role::Admin).await;
    let kit = admin_of(&logged_in(auth, "Kit", NOW).await.session);
    let sam = admin_of(&logged_in(auth, "Sam", NOW).await.session);

    assert_eq!(
        auth.reset_password(&kit, sam.account_id(), home(), NOW)
            .await
            .unwrap(),
        PasswordResetOutcome::Outranked
    );
    // Nothing changed: Sam's password still works and Sam is still signed in.
    assert!(matches!(
        auth.start_login("Sam", PASSWORD, home(), NOW + 1)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
    assert!(
        !auth
            .activity(&kit, None, 50)
            .await
            .unwrap()
            .iter()
            .any(|entry| entry.event == Some(Event::PasswordReset))
    );
}

#[tokio::test]
async fn a_co_admin_gives_users_a_new_password_but_only_the_admin_gives_co_admins_one() {
    // 2026-11-16 (issue #14): Co-Admins don't act on each other.
    let install = install_with_admin().await;
    let auth = &install.auth;
    let (sam, _) = with_account(&install, "Kit", Role::Admin).await;
    let (_, lee) = with_account(&install, "Lee", Role::Admin).await;
    let (_, robin) = with_account(&install, "Robin", Role::Member).await;
    let kit = admin_of(&logged_in(auth, "Kit", NOW).await.session);
    assert!(matches!(
        auth.reset_password(&kit, robin, home(), NOW).await.unwrap(),
        PasswordResetOutcome::Done { .. }
    ));
    assert_eq!(
        auth.reset_password(&kit, lee, home(), NOW).await.unwrap(),
        PasswordResetOutcome::Outranked
    );
    assert!(matches!(
        auth.reset_password(&sam, lee, home(), NOW).await.unwrap(),
        PasswordResetOutcome::Done { .. }
    ));
}

#[tokio::test]
async fn an_admin_changes_their_own_password_on_the_account_page_instead() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let sam = admin_of(&logged_in(auth, "Sam", NOW).await.session);
    assert_eq!(
        auth.reset_password(&sam, sam.account_id(), home(), NOW)
            .await
            .unwrap(),
        PasswordResetOutcome::IsYou
    );
    assert!(matches!(
        log_in(auth, "Sam", NOW + 1).await,
        LoginOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn a_new_password_for_a_deleted_account_says_gone() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let (sam, robin) = with_account(&install, "Robin", Role::Member).await;
    auth.delete_account(&sam, robin, home(), NOW).await.unwrap();
    assert_eq!(
        auth.reset_password(&sam, robin, home(), NOW).await.unwrap(),
        PasswordResetOutcome::Gone
    );
}

#[tokio::test]
async fn a_new_password_keeps_two_factor_and_cancels_a_half_finished_sign_in() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let (sam, robin) = with_account(&install, "Robin", Role::Member).await;
    let robins = logged_in(auth, "Robin", NOW).await;
    let (secret, _, _) = set_up_two_factor(auth, &robins, NOW).await;

    // Robin is halfway through signing in when the password is reset.
    let LoginOutcome::CodeNeeded { pending } = log_in(auth, "Robin", NOW + 30).await else {
        panic!("expected a code to be asked for");
    };
    let temporary = temporary_of(
        auth.reset_password(&sam, robin, home(), NOW + 31)
            .await
            .unwrap(),
    );
    let code = secret.code_at(NOW + 32).unwrap();
    assert!(matches!(
        auth.finish_login_with_code(&pending, &code, home(), NOW + 32)
            .await
            .unwrap(),
        CodeOutcome::Expired
    ));

    // Two-factor is still on: the new password leads to the code.
    assert!(matches!(
        auth.start_login("Robin", &temporary, home(), NOW + 60)
            .await
            .unwrap(),
        LoginOutcome::CodeNeeded { .. }
    ));
}

#[test]
fn temporary_passwords_differ_and_have_no_look_alike_characters() {
    let made: std::collections::HashSet<String> =
        (0..100).map(|_| temporary_password().unwrap()).collect();
    assert_eq!(made.len(), 100);
    for password in &made {
        assert_eq!(password.chars().count(), 20);
        assert!(!password.contains(['0', 'O', '1', 'l', 'I']), "{password}");
        assert_eq!(
            bottleship::auth::new_account_problems(
                "Robin",
                password,
                bottleship::auth::SpacesAllowed::No,
            ),
            (None, None)
        );
    }
}

// ----- bottleship reset-password, on the server (step 15) ------------------------

fn reset_temporary(outcome: ServerReset) -> String {
    match outcome {
        ServerReset::Reset { temporary } => temporary,
        other => panic!("expected a new password, got {other:?}"),
    }
}

#[tokio::test]
#[expect(clippy::disallowed_methods, reason = "testing the server-only command")]
async fn the_server_command_gives_the_admin_a_new_password_and_keeps_two_factor() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    let (_, _, _) = set_up_two_factor(auth, &done, NOW).await;
    let sam = admin_of(&done.session).account_id();

    let temporary = reset_temporary(
        auth.reset_password_from_server_shell(" sam ", NOW + 60)
            .await
            .unwrap(),
    );
    assert_eq!(temporary.chars().count(), 20);
    assert!(auth.must_change_password(sam).await.unwrap());
    // Two-factor stays: the new password leads to the code.
    assert!(matches!(
        auth.start_login("Sam", &temporary, home(), NOW + 90)
            .await
            .unwrap(),
        LoginOutcome::CodeNeeded { .. }
    ));
    let log = auth
        .activity(&admin_of(&done.session), None, 50)
        .await
        .unwrap();
    let entry = log
        .iter()
        .find(|entry| entry.event == Some(Event::PasswordReset))
        .unwrap();
    assert_eq!(entry.actor_name, None);
    assert_eq!(entry.subject.as_deref(), Some("Sam"));
}

#[tokio::test]
#[expect(clippy::disallowed_methods, reason = "testing the server-only command")]
async fn the_server_command_signs_out_browsers_of_the_running_bottleship() {
    let install = install_with_admin().await;
    let browser = logged_in(&install.auth, "Sam", NOW).await;

    // The command opens the same data folder as the running Bottleship.
    let config = Config::with_data_dir(install._folder.path().to_path_buf());
    let command = Auth::new(
        bottleship::db::open(&config).await.unwrap(),
        SecretKey::random().unwrap(),
    );
    reset_temporary(
        command
            .reset_password_from_server_shell("Sam", NOW + 1)
            .await
            .unwrap(),
    );
    assert_eq!(
        install
            .auth
            .session_for_token(&browser.token, NOW + 2)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
#[expect(clippy::disallowed_methods, reason = "testing the server-only command")]
async fn the_server_command_says_when_there_is_no_such_account() {
    let install = install_with_admin().await;
    assert_eq!(
        install
            .auth
            .reset_password_from_server_shell("nobody", NOW)
            .await
            .unwrap(),
        ServerReset::NoSuchAccount
    );
}

// ----- a reset can't be undone by work already under way (review 2026-11-15) -

#[tokio::test]
async fn a_password_change_still_hashing_cannot_undo_a_reset() {
    for round in 0..3 {
        let install = install_with_admin().await;
        let auth = &install.auth;
        let (sam, robin) = with_account(&install, "Robin", Role::Member).await;
        // Someone who knows Robin's old password, signed in as Robin.
        let thief = logged_in(auth, "Robin", NOW).await;
        let thief_session = person_of(&thief.session);

        let (changed, reset) = tokio::join!(
            auth.change_password(
                &thief_session,
                &thief.token,
                PASSWORD,
                "the thief's own password",
                elsewhere(),
                NOW + 1,
            ),
            auth.reset_password(&sam, robin, home(), NOW + 1),
        );
        changed.unwrap();
        let temporary = temporary_of(reset.unwrap());
        // Whatever order they finished in, the reset holds.
        assert!(
            matches!(
                auth.start_login("Robin", &temporary, home(), NOW + 2)
                    .await
                    .unwrap(),
                LoginOutcome::LoggedIn(_)
            ),
            "round {round}: the temporary password must work"
        );
        assert!(auth.must_change_password(robin).await.unwrap());
    }
}

#[tokio::test]
async fn a_sign_in_still_hashing_cannot_outlive_a_reset() {
    for round in 0..5 {
        let install = install_with_admin().await;
        let auth = &install.auth;
        let (sam, robin) = with_account(&install, "Robin", Role::Member).await;
        let (signed_in, reset) = tokio::join!(
            auth.start_login("Robin", PASSWORD, elsewhere(), NOW + 1),
            auth.reset_password(&sam, robin, home(), NOW + 1),
        );
        reset.unwrap();
        // A sign-in with the old password never leaves a working session.
        if let LoginOutcome::LoggedIn(done) = signed_in.unwrap() {
            assert_eq!(
                auth.session_for_token(&done.token, NOW + 2).await.unwrap(),
                None,
                "round {round}: the old password's session must not survive"
            );
        }
    }
}

/// Old rows are cleared away: sessions that ran out or sat idle, email
/// links used or run out over a day ago, alerts dismissed or a week old, and
/// every kind of guessing record past the longest window. Live ones stay
/// (#18).
#[tokio::test]
async fn old_rows_are_forgotten_and_live_ones_stay() {
    let install = install_with_admin().await;
    let day = 24 * 60 * 60;
    let now = NOW + 100 * day;
    install
        .db
        .call(move |db| {
            let account: i64 = db.query_row("SELECT id FROM accounts", [], |row| row.get(0))?;
            // Sessions: (token, last seen, expires): live, ran out, idle.
            for (token, seen, expires) in [
                (1, now - 60, now + day),
                (2, now - 60, now - 1),
                (3, now - 15 * day, now + 30 * day),
            ] {
                db.execute(
                    "INSERT INTO sessions (token_hash, account_id, passed_second_step, created_at, last_seen_at, expires_at)
                     VALUES (?1, ?2, 0, ?3, ?3, ?4)",
                    rusqlite::params![vec![token as u8; 32], account, seen, expires],
                )?;
                db.execute("UPDATE sessions SET last_seen_at = ?1 WHERE token_hash = ?2", rusqlite::params![seen, vec![token as u8; 32]])?;
            }
            // Email links: (code, made, expires, used): waiting, run out
            // just now, run out two days ago, used two days ago, used now.
            for (code, expires, used) in [
                (1, now + 3600, None),
                (2, now - 60, None),
                (3, now - 2 * day, None),
                (4, now + 3600, Some(now - 2 * day)),
                (5, now + 3600, Some(now - 60)),
            ] {
                db.execute(
                    "INSERT INTO email_links (code_hash, account_id, purpose, address, made_at, expires_at, used_at)
                     VALUES (?1, ?2, 'confirm', 'a@example.com', ?3, ?4, ?5)",
                    rusqlite::params![vec![code as u8; 32], account, now - 3 * day, expires, used],
                )?;
            }
            // Alerts: fresh, dismissed, a week and a bit old.
            for (raised, dismissed) in [(now - 60, None), (now - 60, Some(now - 30)), (now - 8 * day, None)] {
                db.execute(
                    "INSERT INTO admin_alerts (account_id, raised_at, dismissed_at) VALUES (?1, ?2, ?3)",
                    rusqlite::params![account, raised, dismissed],
                )?;
            }
            // Guessing records of every kind: recent and old.
            for subject in ["address:192.168.104.1", "forgot-address:192.168.104.1", "invite-address:192.168.104.1", "restore-address:192.168.104.1"] {
                for at in [now - 60, now - 2 * 60 * 60] {
                    db.execute(
                        "INSERT INTO login_failures (subject, at) VALUES (?1, ?2)",
                        rusqlite::params![subject, at],
                    )?;
                }
            }
            bottleship::auth::forget_old_rows(db, now)?;
            Ok(())
        })
        .await
        .unwrap();
    let counts = install
        .db
        .call(|db| {
            let count = |sql: &str| db.query_row(sql, [], |row| row.get::<_, i64>(0));
            Ok((
                count("SELECT COUNT(*) FROM sessions WHERE hex(token_hash) LIKE '0101%'")?,
                count("SELECT COUNT(*) FROM sessions")?,
                count("SELECT COUNT(*) FROM email_links")?,
                count("SELECT COUNT(*) FROM admin_alerts")?,
                count("SELECT COUNT(*) FROM login_failures")?,
            ))
        })
        .await
        .unwrap();
    // Only the live session; links waiting, run out just now, used just
    // now; the fresh alert; the recent record of each of the four kinds.
    assert_eq!(counts, (1, 1, 3, 1, 4));
}

#[tokio::test]
async fn names_in_any_language_but_no_look_alikes() {
    let install = install_with_admin().await;
    let done = logged_in(&install.auth, "sam", NOW).await;
    let make = |name: &'static str| {
        let auth = install.auth.clone();
        let admin = admin_of(&done.session);
        async move {
            auth.create_account(&admin, name, "a long enough password", Role::Member, NOW)
                .await
                .unwrap()
        }
    };
    // Real names in other languages are fine.
    for name in ["Sören", "日本太郎", "Иван"] {
        assert!(
            matches!(make(name).await, NewAccountOutcome::Created(_)),
            "{name}"
        );
    }
    // A Cyrillic "а" inside Latin letters: refused as mixed writing systems.
    assert_eq!(
        make("S\u{0430}m").await,
        NewAccountOutcome::UsernameRefused(UsernameRefused::BadCharacters)
    );
    // Invisible characters (#390): "sam" plus a zero-width space would look
    // like "sam"; a bidi override would show the name backwards.
    for name in [
        "sam\u{200B}",
        "s\u{202E}am",
        "\u{FEFF}sam",
        "sa\u{00AD}m",
        "sam\u{E0041}",
    ] {
        assert_eq!(
            make(name).await,
            NewAccountOutcome::UsernameRefused(UsernameRefused::BadCharacters),
            "{name:?}"
        );
    }
    // Look-alikes of existing names: an "ö" written as two characters,
    // and all-Cyrillic letters that look like Latin "Иван"'s twin.
    assert_eq!(
        make("So\u{0308}ren").await,
        NewAccountOutcome::UsernameTaken
    );
    assert_eq!(make("SÖREN").await, NewAccountOutcome::UsernameTaken);
    // "ѕаm" (Cyrillic s, a) looks like "sam".
    assert_eq!(
        make("\u{0455}\u{0430}m").await,
        NewAccountOutcome::UsernameRefused(UsernameRefused::BadCharacters)
    );
    // A whole word in look-alike letters: Cyrillic "асе" against Latin "ace".
    assert!(matches!(make("ace").await, NewAccountOutcome::Created(_)));
    assert_eq!(
        make("\u{0430}\u{0441}\u{0435}").await,
        NewAccountOutcome::UsernameTaken
    );
}

/// Many wrong tries at one account from many addresses block that account
/// (the loose per-account count); `bottleship unblock <username>` lifts it
/// (2026-11-12 build review: a locked-out admin had no way back but waiting).
#[tokio::test]
#[expect(clippy::disallowed_methods, reason = "testing the server-only command")]
async fn the_server_command_lifts_a_block_on_one_account() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let per_account = limits().per_account.tries;
    for attempt in 0..per_account {
        let from = format!("192.168.{}.{}", attempt % 200, 1 + attempt / 200)
            .parse()
            .unwrap();
        auth.start_login("Sam", "a wrong password", from, NOW + i64::from(attempt))
            .await
            .unwrap();
    }
    let later = NOW + i64::from(per_account) + 1;
    assert!(matches!(
        log_in(auth, "Sam", later).await,
        LoginOutcome::AccountBlocked { .. }
    ));
    assert!(
        auth.unblock_name_from_server_shell(" sam ", later + 1)
            .await
            .unwrap()
    );
    assert!(matches!(
        log_in(auth, "Sam", later + 2).await,
        LoginOutcome::LoggedIn(_)
    ));
    // A name nobody has: nothing to lift.
    assert!(
        !auth
            .unblock_name_from_server_shell("nobody", later + 3)
            .await
            .unwrap()
    );
}

/// Five wrong tries spread over 14 minutes stop the address for a full 15
/// minutes after the last one, as every screen says (2026-11-12 build
/// review: it used to end when the oldest try aged out).
#[tokio::test]
async fn slow_guessing_from_one_address_is_stopped_for_the_whole_window() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let minute = 60;
    for attempt in 0..5_i64 {
        auth.start_login(
            "Sam",
            "a wrong password",
            home(),
            NOW + attempt * 3 * minute + attempt,
        )
        .await
        .unwrap();
    }
    let last = NOW + 4 * 3 * minute + 4;
    // Well after the first try left the window, still stopped.
    assert!(matches!(
        log_in(auth, "Sam", last + 10 * minute).await,
        LoginOutcome::TooManyTries { .. }
    ));
    assert!(matches!(
        log_in(auth, "Sam", last + 15 * minute + 1).await,
        LoginOutcome::LoggedIn(_)
    ));
}

/// "Choose your own password" can't be met by typing the one you have
/// (2026-11-12 build review). Said only after the current one is right.
#[tokio::test]
async fn a_new_password_must_differ_from_the_current_one() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let signed_in = logged_in(auth, "Sam", NOW).await;
    let sam = person_of(&signed_in.session);
    assert_eq!(
        auth.change_password(&sam, &signed_in.token, PASSWORD, PASSWORD, home(), NOW + 1)
            .await
            .unwrap(),
        PasswordChangeOutcome::SameAsCurrent
    );
    // A wrong current password is told as such, whatever the new one is.
    assert_eq!(
        auth.change_password(
            &sam,
            &signed_in.token,
            "not the password",
            "not the password",
            home(),
            NOW + 2
        )
        .await
        .unwrap(),
        PasswordChangeOutcome::WrongPassword
    );
    assert_eq!(
        auth.change_password(
            &sam,
            &signed_in.token,
            PASSWORD,
            "a brand new password",
            home(),
            NOW + 3
        )
        .await
        .unwrap(),
        PasswordChangeOutcome::Changed
    );
}

// ----- the sign-in lockout (#498) -------------------------------------------

/// Sam, an admin with two-factor set up. Returns the install and the secret.
async fn install_with_two_factor() -> (Install, TotpSecret) {
    let install = install_with_admin().await;
    let done = logged_in(&install.auth, "Sam", NOW).await;
    let (secret, _, _) = set_up_two_factor(&install.auth, &done, NOW).await;
    (install, secret)
}

/// Sends the wrong passwords that put "Sam" at the per-account limit, each
/// from its own address so no address is stopped first.
async fn fill_the_password_limit(auth: &Auth, now: i64) {
    for attempt in 0..limits().per_account.tries {
        let outcome = auth
            .start_login("Sam", "a wrong password", spread(attempt), now)
            .await
            .unwrap();
        assert!(
            matches!(
                outcome,
                LoginOutcome::WrongUsernameOrPassword | LoginOutcome::CodeNeeded { .. }
            ),
            "{outcome:?}"
        );
    }
}

async fn events_named(install: &Install, key: &'static str) -> i64 {
    install
        .db
        .call(move |db| {
            db.query_row(
                "SELECT COUNT(*) FROM activity WHERE event = ?1",
                [key],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

async fn go_online(install: &Install) {
    install
        .db
        .call(|db| {
            db.execute(
                "INSERT OR REPLACE INTO settings (key, value)
                 VALUES ('exposure', 'online'), ('caddy_domain', 'example.test')",
                [],
            )
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn admin_with_two_factor_signs_in_while_over_the_password_limit() {
    let (install, secret) = install_with_two_factor().await;
    let auth = &install.auth;
    let later = NOW + 300;
    fill_the_password_limit(auth, later).await;

    // From outside, with the right password: on to the code step.
    let LoginOutcome::CodeNeeded { pending } = auth
        .start_login("Sam", PASSWORD, spread(900), later + 1)
        .await
        .unwrap()
    else {
        panic!("expected to be asked for a code");
    };
    let code = secret.code_at(later + 1).unwrap();
    assert!(matches!(
        auth.finish_login_with_code(&pending, &code, spread(900), later + 1)
            .await
            .unwrap(),
        CodeOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn over_the_limit_a_wrong_password_still_reaches_the_code_step_and_fails_at_the_end() {
    let (install, secret) = install_with_two_factor().await;
    let auth = &install.auth;
    let later = NOW + 300;
    fill_the_password_limit(auth, later).await;

    let right = auth
        .start_login("Sam", PASSWORD, spread(901), later + 1)
        .await
        .unwrap();
    let wrong = auth
        .start_login("Sam", "not the password", spread(902), later + 1)
        .await
        .unwrap();
    let (LoginOutcome::CodeNeeded { pending: real }, LoginOutcome::CodeNeeded { pending: made_up }) =
        (right, wrong)
    else {
        panic!("both must reach the code step");
    };
    // Nothing in the token tells them apart.
    assert_eq!(real.len(), made_up.len());

    // A made-up sign-in never accepts a code, not even a right one, and says
    // what a wrong code says.
    let code = secret.code_at(later + 1).unwrap();
    assert_eq!(
        auth.finish_login_with_code(&made_up, &code, spread(902), later + 1)
            .await
            .unwrap(),
        CodeOutcome::WrongCode
    );
    assert_eq!(
        auth.finish_login_with_code(&made_up, "000000", spread(902), later + 1)
            .await
            .unwrap(),
        CodeOutcome::WrongCode
    );
    // The real one, with a wrong code, says the same.
    assert_eq!(
        auth.finish_login_with_code(&real, "000000", spread(901), later + 1)
            .await
            .unwrap(),
        CodeOutcome::WrongCode
    );
}

/// Over the limit, the address's own tries are used up the same way by right
/// and wrong passwords. If right ones were handed back, whether the address
/// was stopped would say which passwords were right (review of PR #500).
#[tokio::test]
async fn over_the_limit_a_right_password_uses_up_the_address_like_a_wrong_one() {
    let (install, _) = install_with_two_factor().await;
    let auth = &install.auth;
    let later = NOW + 300;
    fill_the_password_limit(auth, later).await;

    for (address, password) in [(903, PASSWORD), (904, "not the password")] {
        for _ in 0..limits().per_address.tries {
            assert!(matches!(
                auth.start_login("Sam", password, spread(address), later + 1)
                    .await
                    .unwrap(),
                LoginOutcome::CodeNeeded { .. }
            ));
        }
        let next = auth
            .start_login("Sam", "another guess", spread(address), later + 1)
            .await
            .unwrap();
        assert!(
            matches!(next, LoginOutcome::TooManyTries { .. }),
            "{password}: {next:?}"
        );
    }
}

#[tokio::test]
async fn made_up_sign_ins_never_use_up_the_real_code_limit() {
    let (install, secret) = install_with_two_factor().await;
    let auth = &install.auth;
    let later = NOW + 300;
    fill_the_password_limit(auth, later).await;
    // A stranger sends many wrong passwords and wrong codes.
    for number in 0..30 {
        let from = spread(1000 + number);
        let LoginOutcome::CodeNeeded { pending } = auth
            .start_login("Sam", "not the password", from, later + 1)
            .await
            .unwrap()
        else {
            panic!("expected the code step");
        };
        auth.finish_login_with_code(&pending, "000000", from, later + 1)
            .await
            .unwrap();
    }
    // The owner still gets in.
    let LoginOutcome::CodeNeeded { pending } = auth
        .start_login("Sam", PASSWORD, spread(950), later + 2)
        .await
        .unwrap()
    else {
        panic!("expected the code step");
    };
    let code = secret.code_at(later + 2).unwrap();
    assert!(matches!(
        auth.finish_login_with_code(&pending, &code, spread(950), later + 2)
            .await
            .unwrap(),
        CodeOutcome::LoggedIn(_)
    ));
}

/// One code try for Sam: the right password, then `typed`, from its own
/// address and its own sign-in, so only the account's own count can stop it.
async fn code_try(auth: &Auth, number: u32, typed: &str, at: i64) -> CodeOutcome {
    let from = spread(2000 + number);
    let LoginOutcome::CodeNeeded { pending } =
        auth.start_login("Sam", PASSWORD, from, at).await.unwrap()
    else {
        panic!("expected the code step");
    };
    auth.finish_login_with_code(&pending, typed, from, at)
        .await
        .unwrap()
}

#[test]
fn wrong_codes_wait_twice_as_long_each_time_up_to_an_hour() {
    use bottleship::auth::{FREE_WRONG_CODES, LONGEST_CODE_WAIT, code_wait_after};
    // 2026-12-09: two free, then 30 s, 1 min, 2 min... up to an hour.
    assert_eq!(FREE_WRONG_CODES, 2);
    assert_eq!(code_wait_after(0), 0);
    assert_eq!(code_wait_after(1), 0);
    assert_eq!(code_wait_after(2), 0);
    assert_eq!(code_wait_after(3), 30);
    assert_eq!(code_wait_after(4), 60);
    assert_eq!(code_wait_after(5), 120);
    assert_eq!(code_wait_after(9), 1920);
    assert_eq!(code_wait_after(10), LONGEST_CODE_WAIT);
    assert_eq!(code_wait_after(1000), LONGEST_CODE_WAIT);
    assert_eq!(code_wait_after(i64::MAX), LONGEST_CODE_WAIT);
}

#[tokio::test]
async fn wrong_codes_wait_silently_and_the_third_tells_the_owner_once() {
    let (install, secret) = install_with_two_factor().await;
    let auth = &install.auth;
    let later = NOW + 300;
    install
        .db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET email = 'sam@example.test', email_confirmed = 1",
                [],
            )
        })
        .await
        .unwrap();
    assert_eq!(CODES_BEFORE_EMAIL, 3);
    // Two wrong codes cost nothing: the right one works at once.
    for number in 0..2 {
        assert_eq!(
            code_try(auth, number, "000000", later).await,
            CodeOutcome::WrongCode
        );
    }
    // The third (a recovery-code shaped one counts too) tells the owner.
    let CodeOutcome::WrongCodeLimitReached { tell } = code_try(auth, 2, "AAAAA-BBBBB", later).await
    else {
        panic!("the third wrong code tells the owner");
    };
    assert_eq!(tell.as_deref(), Some("sam@example.test"));
    assert_eq!(events_named(&install, "code_limit_reached").await, 1);

    // Now a 30-second wait, silent: even the right code gets the wrong-code
    // answer, and nothing new is counted for the account.
    let code = secret.code_at(later + 10).unwrap();
    assert_eq!(
        code_try(auth, 3, &code, later + 10).await,
        CodeOutcome::WrongCode
    );
    // After it, a fourth wrong code: no second email, and a minute's wait.
    assert_eq!(
        code_try(auth, 4, "000000", later + 31).await,
        CodeOutcome::WrongCode
    );
    assert_eq!(events_named(&install, "code_limit_reached").await, 1);
    let code = secret.code_at(later + 31 + 59).unwrap();
    assert_eq!(
        code_try(auth, 5, &code, later + 31 + 59).await,
        CodeOutcome::WrongCode
    );
    // Once the minute is up, the right code signs in and clears the count.
    let code = secret.code_at(later + 31 + 61).unwrap();
    assert!(matches!(
        code_try(auth, 6, &code, later + 31 + 61).await,
        CodeOutcome::LoggedIn(_)
    ));
    // A new run of misses is a new episode: told again on its third.
    let at = later + 31 + 61 + 40;
    for number in 0..2 {
        code_try(auth, 10 + number, "000000", at).await;
    }
    assert!(matches!(
        code_try(auth, 12, "000000", at).await,
        CodeOutcome::WrongCodeLimitReached { .. }
    ));
    assert_eq!(events_named(&install, "code_limit_reached").await, 2);
}

#[tokio::test]
async fn an_old_slip_is_forgotten_after_a_quiet_day() {
    let (install, secret) = install_with_two_factor().await;
    let auth = &install.auth;
    let later = NOW + 300;
    for number in 0..3 {
        code_try(auth, number, "000000", later).await;
    }
    let after_a_day = later + bottleship::auth::CODE_MEMORY + 1;
    let code = secret.code_at(after_a_day).unwrap();
    assert!(matches!(
        code_try(auth, 9, &code, after_a_day).await,
        CodeOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn wrong_passwords_do_not_use_up_the_code_limit() {
    let (install, secret) = install_with_two_factor().await;
    let auth = &install.auth;
    let later = NOW + 300;
    fill_the_password_limit(auth, later).await;
    // The two free wrong codes leave no wait.
    for number in 0..2 {
        let from = spread(4000 + number);
        let LoginOutcome::CodeNeeded { pending } = auth
            .start_login("Sam", PASSWORD, from, later)
            .await
            .unwrap()
        else {
            panic!("expected the code step");
        };
        assert_eq!(
            auth.finish_login_with_code(&pending, "000000", from, later)
                .await
                .unwrap(),
            CodeOutcome::WrongCode
        );
    }
    let LoginOutcome::CodeNeeded { pending } = auth
        .start_login("Sam", PASSWORD, spread(4100), later)
        .await
        .unwrap()
    else {
        panic!("expected the code step");
    };
    let code = secret.code_at(later).unwrap();
    assert!(matches!(
        auth.finish_login_with_code(&pending, &code, spread(4100), later)
            .await
            .unwrap(),
        CodeOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn account_without_two_factor_is_still_blocked_from_outside() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    fill_the_password_limit(auth, NOW).await;
    // The right password, from outside: refused, and the message is the
    // account one (it says a passkey or home still works).
    let blocked = auth
        .start_login("Sam", PASSWORD, spread(5000), NOW + 1)
        .await
        .unwrap();
    assert!(
        matches!(blocked, LoginOutcome::AccountBlocked { wait_seconds } if wait_seconds > 0),
        "{blocked:?}"
    );
}

#[tokio::test]
async fn a_password_from_home_works_while_the_account_is_at_its_limit() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    fill_the_password_limit(auth, NOW).await;
    assert!(matches!(
        auth.start_login_at("Sam", PASSWORD, home(), false, NOW + 1)
            .await
            .unwrap(),
        LoginOutcome::AccountBlocked { .. }
    ));
    assert!(matches!(
        auth.start_login_at("Sam", PASSWORD, home(), true, NOW + 1)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn from_home_the_address_limit_still_applies() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    for attempt in 0..limits().per_address.tries {
        auth.start_login_at(
            "Sam",
            "a wrong password",
            home(),
            true,
            NOW + i64::from(attempt),
        )
        .await
        .unwrap();
    }
    assert!(matches!(
        auth.start_login_at("Sam", PASSWORD, home(), true, NOW + 10)
            .await
            .unwrap(),
        LoginOutcome::TooManyTries { .. }
    ));
}

#[test]
fn the_home_exemption_has_one_switch() {
    assert!(home_gets_higher_account_limit(true, false, false));
    assert!(!home_gets_higher_account_limit(false, false, false));
    // Masked addresses (#497's check): "home" can't be trusted, so no
    // exemption, even for a visit that looks like home (2026-12-09).
    assert!(!home_gets_higher_account_limit(true, true, false));
    // Strict account limits (2026-12-09): home counts like anywhere.
    assert!(!home_gets_higher_account_limit(true, false, true));
}

#[tokio::test]
async fn a_passkey_works_while_the_account_is_at_its_limits() {
    use bottleship::auth::PasskeyStarted;
    let (install, _secret) = install_with_two_factor().await;
    let auth = &install.auth;
    go_online(&install).await;
    let later = NOW + 300;
    fill_the_password_limit(auth, later).await;
    // Put the codes into a wait too.
    for number in 0..4 {
        let from = spread(6000 + number);
        let LoginOutcome::CodeNeeded { pending } = auth
            .start_login("Sam", PASSWORD, from, later)
            .await
            .unwrap()
        else {
            panic!("expected the code step");
        };
        auth.finish_login_with_code(&pending, "000000", from, later)
            .await
            .unwrap();
    }
    // The passkey sign-in starts, and a wrong answer is the usual answer,
    // not "too many tries".
    let from = spread(7000);
    let PasskeyStarted::Options { ceremony, .. } = auth
        .passkey_sign_in_start("Sam", from, later + 1)
        .await
        .unwrap()
    else {
        panic!("a passkey sign-in must start while the account is at its limits");
    };
    assert_eq!(
        auth.passkey_sign_in_finish(&ceremony, "{}", from, later + 1)
            .await
            .unwrap(),
        LoginOutcome::WrongUsernameOrPassword
    );
}

#[tokio::test]
async fn a_failed_passkey_still_counts_against_the_address_and_a_blocked_address_is_refused() {
    use bottleship::auth::PasskeyStarted;
    let install = install_with_admin().await;
    let auth = &install.auth;
    go_online(&install).await;
    let from = spread(8000);
    for attempt in 0..limits().per_address.tries {
        let now = NOW + i64::from(attempt);
        let PasskeyStarted::Options { ceremony, .. } =
            auth.passkey_sign_in_start("Sam", from, now).await.unwrap()
        else {
            panic!("expected options");
        };
        assert_eq!(
            auth.passkey_sign_in_finish(&ceremony, "{}", from, now)
                .await
                .unwrap(),
            LoginOutcome::WrongUsernameOrPassword
        );
    }
    // That address is now over its own limit: refused, passkey or not.
    assert!(matches!(
        auth.passkey_sign_in_start("Sam", from, NOW + 10)
            .await
            .unwrap(),
        PasskeyStarted::TooManyTries { .. }
    ));
    // Failed passkeys never counted against the account's passwords: the
    // right password (online, Sam must set two-factor up) isn't refused.
    assert!(matches!(
        auth.start_login("Sam", PASSWORD, spread(8001), NOW + 11)
            .await
            .unwrap(),
        LoginOutcome::SetUpNeeded { .. }
    ));
}

#[tokio::test]
async fn a_blocked_made_up_name_looks_like_a_blocked_real_one_and_a_passkey_start_does_not_tell() {
    use bottleship::auth::PasskeyStarted;
    let install = install_with_admin().await;
    let auth = &install.auth;
    go_online(&install).await;
    // Spread over many addresses, a made-up name is blocked like a real one.
    for attempt in 0..limits().per_account.tries {
        auth.start_login("Ghost", "wrong password!", spread(5100 + attempt), NOW)
            .await
            .unwrap();
    }
    assert!(matches!(
        auth.start_login("Ghost", "wrong password!", spread(5300), NOW + 1)
            .await
            .unwrap(),
        LoginOutcome::AccountBlocked { .. }
    ));
    // A passkey start gives options for it, as for any name.
    assert!(matches!(
        auth.passkey_sign_in_start("Ghost", spread(5301), NOW + 1)
            .await
            .unwrap(),
        PasskeyStarted::Options { .. }
    ));
}

#[tokio::test]
#[expect(clippy::disallowed_methods, reason = "testing the server-only command")]
async fn the_server_reset_of_two_factor_is_logged_and_gives_the_address_to_tell() {
    let (install, _secret) = install_with_two_factor().await;
    install
        .db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET email = 'sam@example.test', email_confirmed = 1",
                [],
            )
        })
        .await
        .unwrap();
    let outcome = install
        .auth
        .reset_second_step_from_server_shell("Sam", NOW + 5)
        .await
        .unwrap();
    assert_eq!(
        outcome,
        ResetOutcome::Reset {
            tell: Some("sam@example.test".to_string())
        }
    );
    assert_eq!(events_named(&install, "two_factor_reset").await, 1);

    // An unconfirmed address is never told.
    let (install, _secret) = install_with_two_factor().await;
    install
        .db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET email = 'sam@example.test', email_confirmed = 0",
                [],
            )
        })
        .await
        .unwrap();
    assert_eq!(
        install
            .auth
            .reset_second_step_from_server_shell("Sam", NOW + 5)
            .await
            .unwrap(),
        ResetOutcome::Reset { tell: None }
    );
}

// ----- the owner's own security actions (#498 review) ------------------------

/// Many wrong passwords for `name` from many addresses (as a stranger does),
/// until the account is over its limit.
async fn fill_the_limit_for(auth: &Auth, name: &str, now: i64) {
    for attempt in 0..limits().per_account.tries {
        auth.start_login(name, "a wrong password", spread(attempt), now)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_signed_in_owner_over_the_limit_can_still_change_password_and_email() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let (_sam, _robin) = with_account(&install, "Robin", Role::Member).await;
    let done = logged_in(auth, "Robin", NOW).await;
    let who = person_of(&done.session);
    fill_the_limit_for(auth, "Robin", NOW + 1).await;
    // The account really is over its limit for a password sign-in.
    assert!(matches!(
        auth.start_login("Robin", PASSWORD, spread(900), NOW + 2)
            .await
            .unwrap(),
        LoginOutcome::AccountBlocked { .. }
    ));

    let email = auth
        .set_own_email(
            &who,
            PASSWORD,
            Some("robin@example.test"),
            elsewhere(),
            NOW + 3,
        )
        .await
        .unwrap();
    assert!(matches!(email, Ok(EmailChange::Saved { .. })), "{email:?}");
    assert_eq!(
        auth.change_password(
            &who,
            &done.token,
            PASSWORD,
            "a brand new long password",
            elsewhere(),
            NOW + 4,
        )
        .await
        .unwrap(),
        PasswordChangeOutcome::Changed
    );
}

#[tokio::test]
async fn a_signed_in_owner_over_the_limit_can_still_add_and_remove_a_code_app() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let (_sam, _robin) = with_account(&install, "Robin", Role::Member).await;
    let done = logged_in(auth, "Robin", NOW).await;
    fill_the_limit_for(auth, "Robin", NOW + 1).await;
    // Add: the first code confirms the new app.
    let SetUpStart::Started(details) = auth
        .start_second_step(&person_of(&done.session), NOW + 2)
        .await
        .unwrap()
    else {
        panic!("expected set-up to start");
    };
    let code = details.secret.code_at(NOW + 2).unwrap();
    let confirmed = auth
        .confirm_second_step(&done.token, &code, elsewhere(), NOW + 2)
        .await
        .unwrap();
    let SetUpConfirm::Done { result, .. } = confirmed else {
        panic!("a code app must confirm while the account is over its limit: {confirmed:?}");
    };
    // Remove: the password again, and it is not stopped by the account count.
    assert_eq!(
        auth.remove_second_step(&person_of(&result.session), PASSWORD, elsewhere(), NOW + 3)
            .await
            .unwrap(),
        RemoveOutcome::Removed
    );
}

#[tokio::test]
#[expect(clippy::disallowed_methods, reason = "testing the server-only command")]
async fn the_server_reset_clears_the_wrong_code_count() {
    let (install, _secret) = install_with_two_factor().await;
    let auth = &install.auth;
    let later = NOW + 300;
    for number in 0..3 {
        let from = spread(8000 + number);
        let LoginOutcome::CodeNeeded { pending } = auth
            .start_login("Sam", PASSWORD, from, later)
            .await
            .unwrap()
        else {
            panic!("expected the code step");
        };
        auth.finish_login_with_code(&pending, "000000", from, later)
            .await
            .unwrap();
    }
    let code_rows = |install: &Install| {
        let db = install.db.clone();
        async move {
            db.call(|db| {
                db.query_row(
                    "SELECT COUNT(*) FROM login_failures WHERE subject LIKE 'code:%'",
                    [],
                    |row| row.get::<_, i64>(0),
                )
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(code_rows(&install).await, CODES_BEFORE_EMAIL);
    // The server's own reset clears it.
    auth.reset_password_from_server_shell("Sam", later + 1)
        .await
        .unwrap();
    assert_eq!(code_rows(&install).await, 0);
}

#[tokio::test]
async fn the_owner_changing_the_password_clears_the_wrong_code_count() {
    let install = install_with_admin().await;
    let auth = &install.auth;
    let done = logged_in(auth, "Sam", NOW).await;
    install
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO login_failures (subject, at, account_id) VALUES ('code:1', ?1, 1)",
                [NOW],
            )
        })
        .await
        .unwrap();
    assert_eq!(
        auth.change_password(
            &person_of(&done.session),
            &done.token,
            PASSWORD,
            "a brand new long password",
            home(),
            NOW + 1,
        )
        .await
        .unwrap(),
        PasswordChangeOutcome::Changed
    );
    let left: i64 = install
        .db
        .call(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM login_failures WHERE subject = 'code:1'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(left, 0);
}

// ----- the higher cap from home (#498 review) --------------------------------

/// Puts `count` wrong passwords on record for Sam, from many addresses.
async fn put_wrong_passwords(install: &Install, count: u32, now: i64) {
    install
        .db
        .call(move |db| {
            db.execute(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO login_failures (subject, at, account_id)
                 SELECT 'account:1', ?2, 1 FROM n",
                (count, now),
            )
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn from_home_the_account_cap_is_five_hundred_not_none() {
    assert_eq!(HOME_PER_ACCOUNT.tries, 500);
    // Over the usual 50 but under 500: home gets in, outside doesn't.
    let install = install_with_admin().await;
    put_wrong_passwords(&install, 100, NOW).await;
    assert!(matches!(
        install
            .auth
            .start_login_at("Sam", PASSWORD, spread(1), false, NOW + 1)
            .await
            .unwrap(),
        LoginOutcome::AccountBlocked { .. }
    ));
    assert!(matches!(
        install
            .auth
            .start_login_at("Sam", PASSWORD, home(), true, NOW + 1)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
    // At 500 even home is stopped.
    let install = install_with_admin().await;
    put_wrong_passwords(&install, 500, NOW).await;
    assert!(matches!(
        install
            .auth
            .start_login_at("Sam", PASSWORD, home(), true, NOW + 1)
            .await
            .unwrap(),
        LoginOutcome::AccountBlocked { .. }
    ));
}

/// 2026-12-09: the server's own commands are the last way back in, so
/// no limit, wait or setting may stop them. Sam is locked out every way at
/// once: the account's wrong-password limit, the longest code wait, the home
/// address's own limit, and strict account limits on.
#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "testing the server-only commands"
)]
async fn the_server_commands_work_with_every_limit_reached() {
    use bottleship::auth::{ResetOutcome, ServerReset};
    let (install, secret) = install_with_two_factor().await;
    let auth = &install.auth;
    let later = NOW + 300;
    fill_the_password_limit(auth, later).await;
    // Twenty wrong codes: the longest wait.
    install
        .db
        .call(move |db| {
            for at in 0..20 {
                db.execute(
                    "INSERT INTO login_failures (subject, at, account_id) VALUES ('code:1', ?1, 1)",
                    [later + at],
                )?;
            }
            db.execute(
                "INSERT INTO settings (key, value) VALUES ('strict_account_limits', '1')
                 ON CONFLICT(key) DO UPDATE SET value = '1'",
                [],
            )
        })
        .await
        .unwrap();
    for attempt in 0..limits().per_address.tries {
        auth.start_login_at(
            "Sam",
            "a wrong password",
            home(),
            false,
            later + i64::from(attempt),
        )
        .await
        .unwrap();
    }
    let now = later + 30;
    // Stopped every way: the right password and code from home...
    assert!(matches!(
        auth.start_login_at("Sam", PASSWORD, home(), false, now)
            .await
            .unwrap(),
        LoginOutcome::TooManyTries { .. }
    ));
    // ...and from anywhere else the right code is silently refused.
    let from = spread(1500);
    let LoginOutcome::CodeNeeded { pending } =
        auth.start_login("Sam", PASSWORD, from, now).await.unwrap()
    else {
        panic!("expected the code step");
    };
    let code = secret.code_at(now).unwrap();
    assert_eq!(
        auth.finish_login_with_code(&pending, &code, from, now)
            .await
            .unwrap(),
        CodeOutcome::WrongCode
    );

    // The server's commands all work.
    assert!(matches!(
        auth.reset_second_step_from_server_shell("Sam", now)
            .await
            .unwrap(),
        ResetOutcome::Reset { .. }
    ));
    let ServerReset::Reset { temporary } = auth
        .reset_password_from_server_shell("Sam", now)
        .await
        .unwrap()
    else {
        panic!("the password reset must work");
    };
    assert!(
        auth.unblock_from_server_shell(Some(home()), now)
            .await
            .unwrap()
            >= 1
    );
    assert!(
        auth.unblock_name_from_server_shell("Sam", now)
            .await
            .unwrap()
    );
    // And Sam is back in from home with the new password (an admin is then
    // asked to set up two-factor again).
    let back = auth
        .start_login_at("Sam", &temporary, home(), false, now + 1)
        .await
        .unwrap();
    assert!(
        matches!(
            back,
            LoginOutcome::LoggedIn(_) | LoginOutcome::SetUpNeeded { .. }
        ),
        "{back:?}"
    );
}

/// Review, 2026-12-09: the hourly tidy keeps wrong codes for their day.
#[tokio::test]
async fn the_tidy_keeps_wrong_codes_for_a_day() {
    let (install, secret) = install_with_two_factor().await;
    let auth = &install.auth;
    let later = NOW + 300;
    for number in 0..3 {
        code_try(auth, number, "000000", later).await;
    }
    // Three hours on (every sign-in tidies old tries), the count still
    // stands: the next wrong code waits a minute, so the right one just
    // after is still refused.
    let on = later + 3 * 60 * 60;
    code_try(auth, 20, "000000", on).await;
    let code = secret.code_at(on + 5).unwrap();
    assert_eq!(
        code_try(auth, 21, &code, on + 5).await,
        CodeOutcome::WrongCode
    );
}
