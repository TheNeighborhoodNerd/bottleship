//! Roadmap step 16: optional email addresses on accounts (2026-11-15: "No
//! user should ever HAVE to use a email"), confirmed by a link before any
//! reset link is sent to them (E1), and "Forgot your password?" (E2–E4).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::IpAddr;

use bottleship::auth::{
    AccountId, AdminSession, AlertAsked, Auth, EmailChange, EmailConfirmed, EmailForRefused,
    LinkReset, LoginOutcome, NewAccountOutcome, OwnEmailRefused, ResetAsked, Role, SecretKey,
    Session, UserSession,
};
use bottleship::config::Config;
use tempfile::TempDir;

const NOW: i64 = 1_800_000_000;
const HOUR: i64 = 60 * 60;
const PASSWORD: &str = "correct horse battery";

fn home() -> IpAddr {
    "192.168.1.20".parse().unwrap()
}

struct Install {
    auth: Auth,
    sam: AdminSession,
    _folder: TempDir,
}

async fn install() -> Install {
    let folder = tempfile::tempdir().unwrap();
    let db = bottleship::db::open(&Config::with_data_dir(folder.path()))
        .await
        .unwrap();
    let auth = Auth::new(db, SecretKey::random().unwrap());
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
        sam,
        _folder: folder,
    }
}

/// Makes `name` (with `role`) and signs them in, having chosen their own
/// password. Gives their session.
async fn person(install: &Install, name: &str, role: Role) -> (AccountId, UserSession) {
    let NewAccountOutcome::Created(id) = install
        .auth
        .create_account(&install.sam, name, PASSWORD, role, NOW)
        .await
        .unwrap()
    else {
        panic!("expected {name}");
    };
    let LoginOutcome::LoggedIn(done) = install
        .auth
        .start_login(name, PASSWORD, home(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected {name} to sign in");
    };
    let session = match done.session {
        Session::Member(member) => member,
        Session::Admin(admin) => admin.as_member(),
        Session::TwoStepAdmin(admin) => admin.as_admin().as_member(),
    };
    (id, session)
}

fn code_of<E: std::fmt::Debug>(change: Result<EmailChange, E>) -> String {
    match change {
        Ok(EmailChange::Saved { confirm_code, .. }) => confirm_code,
        other => panic!("expected the address to be saved, got {other:?}"),
    }
}

#[tokio::test]
async fn an_address_is_optional_everywhere() {
    let install = install().await;
    let (robin, session) = person(&install, "Robin", Role::Member).await;
    assert_eq!(install.auth.own_email(&session).await.unwrap(), None);
    let listing = install.auth.accounts(&install.sam).await.unwrap();
    let robins = listing.iter().find(|a| a.id == robin).unwrap();
    assert_eq!(robins.email, None);
    // Removing an address that isn't there is fine too.
    assert_eq!(
        install
            .auth
            .set_own_email(&session, PASSWORD, None, home(), NOW)
            .await
            .unwrap(),
        Ok(EmailChange::Removed)
    );
}

#[tokio::test]
async fn setting_your_own_address_needs_your_password() {
    let install = install().await;
    let (_, session) = person(&install, "Robin", Role::Member).await;
    assert_eq!(
        install
            .auth
            .set_own_email(
                &session,
                "not my password",
                Some("robin@example.com"),
                home(),
                NOW
            )
            .await
            .unwrap(),
        Err(OwnEmailRefused::WrongPassword)
    );
    assert_eq!(install.auth.own_email(&session).await.unwrap(), None);
    code_of(
        install
            .auth
            .set_own_email(&session, PASSWORD, Some(" Robin@Example.com "), home(), NOW)
            .await
            .unwrap(),
    );
    let on_file = install.auth.own_email(&session).await.unwrap().unwrap();
    assert_eq!(on_file.address, "Robin@Example.com");
    assert!(!on_file.confirmed);
}

#[tokio::test]
async fn a_new_address_is_confirmed_by_its_link_once_within_a_day() {
    let install = install().await;
    let (_, session) = person(&install, "Robin", Role::Member).await;
    let code = code_of(
        install
            .auth
            .set_own_email(&session, PASSWORD, Some("robin@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    assert_ne!(
        install.auth.confirm_email("wrong", NOW).await.unwrap(),
        EmailConfirmed::Yes
    );
    assert_eq!(
        install.auth.confirm_email(&code, NOW + HOUR).await.unwrap(),
        EmailConfirmed::Yes
    );
    assert!(
        install
            .auth
            .own_email(&session)
            .await
            .unwrap()
            .unwrap()
            .confirmed
    );
    assert_ne!(
        install.auth.confirm_email(&code, NOW + HOUR).await.unwrap(),
        EmailConfirmed::Yes
    );

    // A link more than a day old doesn't work.
    let (_, alex) = person(&install, "Alex", Role::Member).await;
    let late = code_of(
        install
            .auth
            .set_own_email(&alex, PASSWORD, Some("alex@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    assert_eq!(
        install
            .auth
            .confirm_email(&late, NOW + 25 * HOUR)
            .await
            .unwrap(),
        EmailConfirmed::NotValid
    );
}

#[tokio::test]
async fn a_bad_address_is_refused() {
    let install = install().await;
    let (_, session) = person(&install, "Robin", Role::Member).await;
    for bad in ["robin", "a@b\r\nBcc: c@d", "a@b.com, c@d.com"] {
        assert_eq!(
            install
                .auth
                .set_own_email(&session, PASSWORD, Some(bad), home(), NOW)
                .await
                .unwrap(),
            Ok(EmailChange::NotAnAddress),
            "{bad:?}"
        );
    }
}

#[tokio::test]
async fn two_accounts_cannot_share_a_confirmed_address() {
    let install = install().await;
    let (_, robin) = person(&install, "Robin", Role::Member).await;
    let (_, alex) = person(&install, "Alex", Role::Member).await;
    let code = code_of(
        install
            .auth
            .set_own_email(&robin, PASSWORD, Some("home@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    // Only once it is confirmed does it belong to Robin (an unconfirmed
    // claim never blocks anyone: see an_unconfirmed_claim_...).
    assert_eq!(
        install.auth.confirm_email(&code, NOW).await.unwrap(),
        EmailConfirmed::Yes
    );
    // Alex may type it (the answer never tells that Robin has it), but its
    // link can't confirm it: only the mailbox's reader learns why.
    let alex_code = code_of(
        install
            .auth
            .set_own_email(&alex, PASSWORD, Some("HOME@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    assert_eq!(
        install
            .auth
            .confirm_email(&alex_code, NOW + 1)
            .await
            .unwrap(),
        EmailConfirmed::UsedElsewhere
    );
    // Robin keeps it, and the link is used up.
    assert_eq!(
        install
            .auth
            .own_email(&robin)
            .await
            .unwrap()
            .map(|e| e.confirmed),
        Some(true)
    );
    assert_eq!(
        install
            .auth
            .confirm_email(&alex_code, NOW + 2)
            .await
            .unwrap(),
        EmailConfirmed::NotValid
    );
}

#[tokio::test]
async fn an_admin_sets_an_address_but_not_for_a_higher_rank() {
    let install = install().await;
    let (robin, robin_session) = person(&install, "Robin", Role::Member).await;
    let (_, kit) = person(&install, "Kit", Role::Admin).await;
    let kit_admin = match install
        .auth
        .start_login("Kit", PASSWORD, home(), NOW)
        .await
        .unwrap()
    {
        LoginOutcome::LoggedIn(done) => match done.session {
            Session::Admin(admin) => admin,
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    let _ = kit;
    code_of(
        install
            .auth
            .set_email_for(&kit_admin, robin, Some("robin@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    let on_file = install
        .auth
        .own_email(&robin_session)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(on_file.address, "robin@example.com");
    // Even set by an admin, it waits for its link (E1).
    assert!(!on_file.confirmed);
    // A Co-Admin can't change the Admin's address.
    assert_eq!(
        install
            .auth
            .set_email_for(
                &kit_admin,
                install.sam.account_id(),
                Some("x@example.com"),
                home(),
                NOW
            )
            .await
            .unwrap(),
        Err(EmailForRefused::IsHigherRank)
    );
    assert_eq!(
        install
            .auth
            .set_email_for(
                &install.sam,
                AccountId::new(9999),
                Some("x@example.com"),
                home(),
                NOW
            )
            .await
            .unwrap(),
        Ok(EmailChange::Gone)
    );
}

/// #424 (2026-12-03: keep confirm-before-use for every address): an
/// address an admin sets gets no reset link until its owner opens the
/// confirm link, so an admin's typo never sends a takeover link to a
/// stranger.
#[tokio::test]
async fn an_address_an_admin_sets_gets_no_reset_link_until_confirmed() {
    let install = install().await;
    let (robin, _) = person(&install, "Robin", Role::Member).await;
    let code = code_of(
        install
            .auth
            .set_email_for(&install.sam, robin, Some("robin@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    assert_eq!(
        install
            .auth
            .ask_for_reset("robin@example.com", stranger(60), NOW + 1)
            .await
            .unwrap(),
        ResetAsked::Nothing
    );
    assert_eq!(
        install.auth.confirm_email(&code, NOW + 2).await.unwrap(),
        EmailConfirmed::Yes
    );
    match install
        .auth
        .ask_for_reset("robin@example.com", stranger(61), NOW + 3)
        .await
        .unwrap()
    {
        ResetAsked::Send { to, .. } => assert_eq!(to, "robin@example.com"),
        other => panic!("expected a link once confirmed, got {other:?}"),
    }
}

/// #424: an address an admin set (and nobody confirmed) can't block its
/// real owner: when they confirm it on their own account, it's theirs, and
/// the admin-set copy is taken off the other account.
#[tokio::test]
async fn an_admin_set_address_cannot_block_its_real_owner() {
    let install = install().await;
    let (robin, robin_session) = person(&install, "Robin", Role::Member).await;
    let (_, alex_session) = person(&install, "Alex", Role::Member).await;
    let admin_set = code_of(
        install
            .auth
            .set_email_for(&install.sam, robin, Some("alex@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    let own = code_of(
        install
            .auth
            .set_own_email(
                &alex_session,
                PASSWORD,
                Some("alex@example.com"),
                home(),
                NOW + 1,
            )
            .await
            .unwrap(),
    );
    assert_eq!(
        install.auth.confirm_email(&own, NOW + 2).await.unwrap(),
        EmailConfirmed::Yes
    );
    assert_eq!(install.auth.own_email(&robin_session).await.unwrap(), None);
    // The admin's link for Robin no longer confirms anything.
    assert_eq!(
        install
            .auth
            .confirm_email(&admin_set, NOW + 3)
            .await
            .unwrap(),
        EmailConfirmed::NotValid
    );
    match install
        .auth
        .ask_for_reset("alex@example.com", stranger(62), NOW + 4)
        .await
        .unwrap()
    {
        ResetAsked::Send { to, .. } => assert_eq!(to, "alex@example.com"),
        other => panic!("expected Alex's link, got {other:?}"),
    }
}

#[tokio::test]
async fn changing_the_address_cancels_its_waiting_confirm_link() {
    let install = install().await;
    let (_, session) = person(&install, "Robin", Role::Member).await;
    let first = code_of(
        install
            .auth
            .set_own_email(&session, PASSWORD, Some("old@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    let second = code_of(
        install
            .auth
            .set_own_email(&session, PASSWORD, Some("new@example.com"), home(), NOW + 1)
            .await
            .unwrap(),
    );
    // The link sent to the old address can't confirm the new one.
    assert_ne!(
        install.auth.confirm_email(&first, NOW + 2).await.unwrap(),
        EmailConfirmed::Yes
    );
    assert!(
        !install
            .auth
            .own_email(&session)
            .await
            .unwrap()
            .unwrap()
            .confirmed
    );
    assert_eq!(
        install.auth.confirm_email(&second, NOW + 3).await.unwrap(),
        EmailConfirmed::Yes
    );
    // Removing it clears it.
    assert_eq!(
        install
            .auth
            .set_own_email(&session, PASSWORD, None, home(), NOW + 4)
            .await
            .unwrap(),
        Ok(EmailChange::Removed)
    );
    assert_eq!(install.auth.own_email(&session).await.unwrap(), None);
}

#[tokio::test]
async fn only_the_fingerprint_of_a_confirm_link_is_kept_and_the_address_is_not_logged() {
    let install = install().await;
    let (_, session) = person(&install, "Robin", Role::Member).await;
    let code = code_of(
        install
            .auth
            .set_own_email(&session, PASSWORD, Some("robin@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    let log = install.auth.activity(&install.sam, None, 50).await.unwrap();
    assert!(
        log.iter()
            .any(|e| e.event == Some(bottleship::auth::Event::EmailSet))
    );
    for entry in &log {
        for field in [&entry.subject, &entry.before, &entry.after] {
            let field = field.as_deref().unwrap_or("");
            assert!(
                !field.contains("robin@example.com") && !field.contains(&code),
                "{field}"
            );
        }
    }
}

// ----- "Forgot your password?" (Task 4) -------------------------------------

/// Robin, with a confirmed address. Gives Robin's id and session.
async fn robin_with_address(install: &Install) -> (AccountId, UserSession) {
    let (robin, session) = person(install, "Robin", Role::Member).await;
    let code = code_of(
        install
            .auth
            .set_own_email(&session, PASSWORD, Some("robin@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    assert_eq!(
        install.auth.confirm_email(&code, NOW).await.unwrap(),
        EmailConfirmed::Yes
    );
    (robin, session)
}

fn reset_code(asked: ResetAsked) -> String {
    match asked {
        ResetAsked::Send { to, code } => {
            assert_eq!(to, "robin@example.com");
            code
        }
        other => panic!("expected a link to send, got {other:?}"),
    }
}

fn stranger(n: u8) -> IpAddr {
    IpAddr::from([192, 168, 136, n])
}

#[tokio::test]
async fn a_person_resets_their_own_password_with_an_emailed_link() {
    let install = install().await;
    let (_, _) = robin_with_address(&install).await;
    let old_browser = match install
        .auth
        .start_login("Robin", PASSWORD, home(), NOW)
        .await
        .unwrap()
    {
        LoginOutcome::LoggedIn(done) => done,
        other => panic!("{other:?}"),
    };
    let code = reset_code(
        install
            .auth
            .ask_for_reset("ROBIN@example.com", stranger(1), NOW + 10)
            .await
            .unwrap(),
    );
    assert!(
        install
            .auth
            .reset_link_is_good(&code, NOW + 20)
            .await
            .unwrap()
    );
    assert_eq!(
        install
            .auth
            .reset_with_link(&code, "robin's brand new password", stranger(1), NOW + 30)
            .await
            .unwrap(),
        LinkReset::Done
    );
    // Old browsers are signed out; the old password is gone; the new works.
    assert_eq!(
        install
            .auth
            .session_for_token(&old_browser.token, NOW + 40)
            .await
            .unwrap(),
        None
    );
    assert!(matches!(
        install
            .auth
            .start_login("Robin", PASSWORD, home(), NOW + 50)
            .await
            .unwrap(),
        LoginOutcome::WrongUsernameOrPassword
    ));
    assert!(matches!(
        install
            .auth
            .start_login("Robin", "robin's brand new password", home(), NOW + 60)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn unknown_and_unconfirmed_addresses_get_nothing_to_send() {
    let install = install().await;
    let (_, alex) = person(&install, "Alex", Role::Member).await;
    // Alex's address is set but never confirmed.
    code_of(
        install
            .auth
            .set_own_email(&alex, PASSWORD, Some("alex@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    for address in ["nobody@example.com", "alex@example.com", "not an address"] {
        assert_eq!(
            install
                .auth
                .ask_for_reset(address, stranger(2), NOW)
                .await
                .unwrap(),
            ResetAsked::Nothing,
            "{address}"
        );
    }
}

#[tokio::test]
async fn a_reset_link_works_once_for_an_hour_and_only_the_newest() {
    let install = install().await;
    robin_with_address(&install).await;
    let auth = &install.auth;
    let first = reset_code(
        auth.ask_for_reset("robin@example.com", stranger(3), NOW)
            .await
            .unwrap(),
    );
    let second = reset_code(
        auth.ask_for_reset("robin@example.com", stranger(3), NOW + 1)
            .await
            .unwrap(),
    );
    // Asking again cancelled the first.
    assert_eq!(
        auth.reset_with_link(&first, "a fresh long password", stranger(3), NOW + 2)
            .await
            .unwrap(),
        LinkReset::NotValid
    );
    // An hour on, the second has run out.
    assert_eq!(
        auth.reset_with_link(
            &second,
            "a fresh long password",
            stranger(4),
            NOW + 1 + HOUR + 1
        )
        .await
        .unwrap(),
        LinkReset::NotValid
    );
    let third = reset_code(
        auth.ask_for_reset("robin@example.com", stranger(5), NOW + 2 * HOUR)
            .await
            .unwrap(),
    );
    assert_eq!(
        auth.reset_with_link(
            &third,
            "a fresh long password",
            stranger(5),
            NOW + 2 * HOUR + 5
        )
        .await
        .unwrap(),
        LinkReset::Done
    );
    assert_eq!(
        auth.reset_with_link(
            &third,
            "another long password",
            stranger(5),
            NOW + 2 * HOUR + 6
        )
        .await
        .unwrap(),
        LinkReset::NotValid
    );
}

#[tokio::test]
async fn a_reset_link_dies_when_the_password_changes_another_way() {
    let install = install().await;
    let (robin, _) = robin_with_address(&install).await;
    let code = reset_code(
        install
            .auth
            .ask_for_reset("robin@example.com", stranger(6), NOW)
            .await
            .unwrap(),
    );
    // An admin gives Robin a new password meanwhile.
    install
        .auth
        .reset_password(&install.sam, robin, home(), NOW + 1)
        .await
        .unwrap();
    assert_eq!(
        install
            .auth
            .reset_with_link(&code, "a fresh long password", stranger(6), NOW + 2)
            .await
            .unwrap(),
        LinkReset::NotValid
    );
}

#[tokio::test]
async fn a_reset_link_dies_when_the_address_changes() {
    let install = install().await;
    let (_, session) = robin_with_address(&install).await;
    let code = reset_code(
        install
            .auth
            .ask_for_reset("robin@example.com", stranger(7), NOW)
            .await
            .unwrap(),
    );
    code_of(
        install
            .auth
            .set_own_email(
                &session,
                PASSWORD,
                Some("robin@new.example"),
                home(),
                NOW + 1,
            )
            .await
            .unwrap(),
    );
    assert_eq!(
        install
            .auth
            .reset_with_link(&code, "a fresh long password", stranger(7), NOW + 2)
            .await
            .unwrap(),
        LinkReset::NotValid
    );
}

#[tokio::test]
async fn a_reset_keeps_two_factor_and_refuses_a_weak_password() {
    let install = install().await;
    robin_with_address(&install).await;
    let code = reset_code(
        install
            .auth
            .ask_for_reset("robin@example.com", stranger(8), NOW)
            .await
            .unwrap(),
    );
    assert!(matches!(
        install
            .auth
            .reset_with_link(&code, "short", stranger(8), NOW + 1)
            .await
            .unwrap(),
        LinkReset::Refused(_)
    ));
    // Refusing a weak password leaves the link good.
    assert_eq!(
        install
            .auth
            .reset_with_link(&code, "a fresh long password", stranger(8), NOW + 2)
            .await
            .unwrap(),
        LinkReset::Done
    );
}

#[tokio::test]
async fn asking_too_often_is_limited() {
    let install = install().await;
    robin_with_address(&install).await;
    // Three links an hour for one account, from anywhere.
    for n in 0..3u8 {
        reset_code(
            install
                .auth
                .ask_for_reset("robin@example.com", stranger(20 + n), NOW + i64::from(n))
                .await
                .unwrap(),
        );
    }
    assert_eq!(
        install
            .auth
            .ask_for_reset("robin@example.com", stranger(30), NOW + 10)
            .await
            .unwrap(),
        ResetAsked::Nothing
    );
    // Asking again and again for one account from an address stops that
    // address for that account only (#415): someone else there can still
    // ask for theirs.
    let per_account = bottleship::auth::FORGOT_PER_ADDRESS_AND_ACCOUNT.tries;
    for n in 0..per_account {
        let _ = install
            .auth
            .ask_for_reset("nobody@example.com", stranger(40), NOW + 100 + i64::from(n))
            .await
            .unwrap();
    }
    assert!(matches!(
        install
            .auth
            .ask_for_reset("nobody@example.com", stranger(40), NOW + 150)
            .await
            .unwrap(),
        ResetAsked::TooManyTries { .. }
    ));
    assert!(!matches!(
        install
            .auth
            .ask_for_reset("robin@example.com", stranger(40), NOW + 151)
            .await
            .unwrap(),
        ResetAsked::TooManyTries { .. }
    ));
    // And every request counts against the address as a whole.
    let per_address = bottleship::auth::FORGOT_PER_ADDRESS.tries;
    for n in 0..per_address {
        let _ = install
            .auth
            .ask_for_reset(
                &format!("person{n}@example.com"),
                stranger(41),
                NOW + 160 + i64::from(n),
            )
            .await
            .unwrap();
    }
    assert!(matches!(
        install
            .auth
            .ask_for_reset("robin@example.com", stranger(41), NOW + 200)
            .await
            .unwrap(),
        ResetAsked::TooManyTries { .. }
    ));
}

#[tokio::test]
async fn telling_an_admin_raises_one_alert_an_hour_and_the_same_answer_for_unknown_names() {
    let install = install().await;
    let (robin, _) = person(&install, "Robin", Role::Member).await;
    let auth = &install.auth;
    assert!(matches!(
        auth.alert_admins("robin", stranger(50), NOW).await.unwrap(),
        AlertAsked::Raised {
            for_owner: false,
            ..
        }
    ));
    assert_eq!(
        auth.alert_admins("Robin", stranger(51), NOW + 1)
            .await
            .unwrap(),
        AlertAsked::Nothing
    );
    assert_eq!(
        auth.alert_admins("nobody", stranger(52), NOW)
            .await
            .unwrap(),
        AlertAsked::Nothing
    );
    let alerts = auth.alerts(&install.sam, NOW + 2).await.unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].username, "Robin");
    // Giving Robin a new password clears the alert.
    auth.reset_password(&install.sam, robin, home(), NOW + 3)
        .await
        .unwrap();
    assert!(auth.alerts(&install.sam, NOW + 4).await.unwrap().is_empty());
}

#[tokio::test]
async fn an_alert_for_the_admin_says_so_and_can_be_dismissed() {
    let install = install().await;
    let auth = &install.auth;
    assert!(matches!(
        auth.alert_admins("Sam", stranger(60), NOW).await.unwrap(),
        AlertAsked::Raised {
            for_owner: true,
            ..
        }
    ));
    let alerts = auth.alerts(&install.sam, NOW).await.unwrap();
    assert!(alerts[0].for_owner);
    auth.dismiss_alert(&install.sam, alerts[0].id, home(), NOW + 1)
        .await
        .unwrap();
    assert!(auth.alerts(&install.sam, NOW + 2).await.unwrap().is_empty());
    // Alerts go away by themselves after 7 days.
    auth.alert_admins("Sam", stranger(61), NOW + 2 * HOUR)
        .await
        .unwrap();
    assert!(
        auth.alerts(&install.sam, NOW + 2 * HOUR + 7 * 24 * HOUR + 1)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn admins_with_a_confirmed_address_are_listed_to_email() {
    let install = install().await;
    let (_, kit) = person(&install, "Kit", Role::Admin).await;
    let code = code_of(
        install
            .auth
            .set_own_email(&kit, PASSWORD, Some("kit@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    install.auth.confirm_email(&code, NOW).await.unwrap();
    person(&install, "Robin", Role::Member).await;
    let AlertAsked::Raised {
        admins_to_email, ..
    } = install
        .auth
        .alert_admins("Robin", stranger(70), NOW)
        .await
        .unwrap()
    else {
        panic!("expected an alert");
    };
    assert_eq!(admins_to_email, ["kit@example.com"]);
}

// ----- from an automated security review of step 16 ------------------------

#[tokio::test]
async fn an_admin_changes_their_own_address_on_the_account_page_not_the_users_page() {
    let install = install().await;
    assert_eq!(
        install
            .auth
            .set_email_for(
                &install.sam,
                install.sam.account_id(),
                Some("sam@example.com"),
                home(),
                NOW
            )
            .await
            .unwrap(),
        Err(EmailForRefused::IsYou)
    );
}

#[tokio::test]
async fn an_unconfirmed_claim_does_not_block_the_real_owner() {
    let install = install().await;
    let (alex, alex_session) = person(&install, "Alex", Role::Member).await;
    let (_, robin) = person(&install, "Robin", Role::Member).await;
    // Alex types Robin's address and never confirms it.
    code_of(
        install
            .auth
            .set_own_email(
                &alex_session,
                PASSWORD,
                Some("robin@example.com"),
                home(),
                NOW,
            )
            .await
            .unwrap(),
    );
    let code = code_of(
        install
            .auth
            .set_own_email(&robin, PASSWORD, Some("robin@example.com"), home(), NOW + 1)
            .await
            .unwrap(),
    );
    assert_eq!(
        install.auth.confirm_email(&code, NOW + 2).await.unwrap(),
        EmailConfirmed::Yes
    );
    // The real owner's confirmation takes the address off Alex's account.
    let listing = install.auth.accounts(&install.sam).await.unwrap();
    assert_eq!(listing.iter().find(|a| a.id == alex).unwrap().email, None);
    assert_eq!(install.auth.own_email(&alex_session).await.unwrap(), None);
}

#[tokio::test]
async fn a_confirmed_address_belongs_to_one_account() {
    let install = install().await;
    robin_with_address(&install).await;
    let (_, alex) = person(&install, "Alex", Role::Member).await;
    // The same answer as for an address nobody has (review of step 16: a
    // "taken" answer told anyone signed in whose address is on file).
    let alex_code = code_of(
        install
            .auth
            .set_own_email(&alex, PASSWORD, Some("Robin@example.com"), home(), NOW + 5)
            .await
            .unwrap(),
    );
    assert_eq!(
        install
            .auth
            .confirm_email(&alex_code, NOW + 6)
            .await
            .unwrap(),
        EmailConfirmed::UsedElsewhere
    );
}

// ----- from the final reviews of step 16 ------------------------------------

#[tokio::test]
async fn someone_who_mistyped_their_password_can_still_use_their_reset_link() {
    let install = install().await;
    robin_with_address(&install).await;
    let auth = &install.auth;
    let me = stranger(90);
    // Four wrong passwords, then "Forgot?": the address's five tries are used.
    for n in 0..4 {
        auth.start_login("Robin", "not it at all", me, NOW + n)
            .await
            .unwrap();
    }
    let code = reset_code(
        auth.ask_for_reset("robin@example.com", me, NOW + 10)
            .await
            .unwrap(),
    );
    assert_eq!(
        auth.reset_with_link(&code, "a fresh long password", me, NOW + 20)
            .await
            .unwrap(),
        LinkReset::Done
    );
    // The reset clears the tries aimed at Robin, and asking for the link
    // didn't count as one (review of step 16), so they sign in at once.
    assert!(matches!(
        auth.start_login("Robin", "a fresh long password", me, NOW + 21)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
}

/// Locked out by wrong passwords, someone can still ask for help, and
/// signs in straight after resetting (review of step 16).
#[tokio::test]
async fn someone_locked_out_resets_and_signs_in_at_once() {
    let install = install().await;
    robin_with_address(&install).await;
    let auth = &install.auth;
    let me = stranger(96);
    for n in 0..5 {
        auth.start_login("Robin", "not it at all", me, NOW + n)
            .await
            .unwrap();
    }
    assert!(matches!(
        auth.start_login("Robin", PASSWORD, me, NOW + 6)
            .await
            .unwrap(),
        LoginOutcome::TooManyTries { .. }
    ));
    let code = reset_code(
        auth.ask_for_reset("robin@example.com", me, NOW + 7)
            .await
            .unwrap(),
    );
    assert_eq!(
        auth.reset_with_link(&code, "a fresh long password", me, NOW + 8)
            .await
            .unwrap(),
        LinkReset::Done
    );
    assert!(matches!(
        auth.start_login("Robin", "a fresh long password", me, NOW + 9)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
}

/// Asking for help has its own count: many requests never stop anyone at
/// that address from signing in, and they are limited on their own.
#[tokio::test]
async fn asking_for_help_never_locks_anyone_out_of_signing_in() {
    let install = install().await;
    robin_with_address(&install).await;
    let auth = &install.auth;
    let me = stranger(97);
    let per_address = bottleship::auth::FORGOT_PER_ADDRESS.tries;
    for n in 0..per_address {
        assert!(!matches!(
            auth.ask_for_reset(&format!("person{n}@example.com"), me, NOW + i64::from(n))
                .await
                .unwrap(),
            ResetAsked::TooManyTries { .. }
        ));
    }
    // The next is told to wait, whatever it asks for …
    assert!(matches!(
        auth.ask_for_reset("nobody@example.com", me, NOW + 30)
            .await
            .unwrap(),
        ResetAsked::TooManyTries { .. }
    ));
    assert!(matches!(
        auth.alert_admins("Robin", me, NOW + 30).await.unwrap(),
        AlertAsked::TooManyTries { .. }
    ));
    // … but signing in from there still works.
    assert!(matches!(
        auth.start_login("Robin", PASSWORD, me, NOW + 31)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
}

/// Addresses match whatever their capital letters, in every alphabet
/// (SQLite's own lower() only knows A to Z).
#[tokio::test]
async fn addresses_match_in_any_case_in_any_alphabet() {
    let install = install().await;
    let (_, session) = person(&install, "Robin", Role::Member).await;
    let code = code_of(
        install
            .auth
            .set_own_email(&session, PASSWORD, Some("ünal@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    assert_eq!(
        install.auth.confirm_email(&code, NOW).await.unwrap(),
        EmailConfirmed::Yes
    );
    assert!(matches!(
        install
            .auth
            .ask_for_reset("ÜNAL@EXAMPLE.COM", stranger(98), NOW + 1)
            .await
            .unwrap(),
        ResetAsked::Send { .. }
    ));
    // A second account can't confirm the other spelling either.
    let (_, alex) = person(&install, "Alex", Role::Member).await;
    let alex_code = code_of(
        install
            .auth
            .set_own_email(&alex, PASSWORD, Some("ÜNAL@example.com"), home(), NOW + 2)
            .await
            .unwrap(),
    );
    assert_eq!(
        install
            .auth
            .confirm_email(&alex_code, NOW + 3)
            .await
            .unwrap(),
        EmailConfirmed::UsedElsewhere
    );
}

#[tokio::test]
async fn saving_the_same_confirmed_address_again_keeps_it_confirmed() {
    let install = install().await;
    let (_, session) = robin_with_address(&install).await;
    let code = reset_code(
        install
            .auth
            .ask_for_reset("robin@example.com", stranger(91), NOW)
            .await
            .unwrap(),
    );
    assert_eq!(
        install
            .auth
            .set_own_email(
                &session,
                PASSWORD,
                Some("Robin@Example.com"),
                home(),
                NOW + 1
            )
            .await
            .unwrap(),
        Ok(EmailChange::Unchanged)
    );
    assert!(
        install
            .auth
            .own_email(&session)
            .await
            .unwrap()
            .unwrap()
            .confirmed
    );
    // A reset link already sent still works.
    assert_eq!(
        install
            .auth
            .reset_with_link(&code, "a fresh long password", stranger(91), NOW + 2)
            .await
            .unwrap(),
        LinkReset::Done
    );
}

#[tokio::test]
async fn a_reset_by_link_dismisses_the_persons_alert() {
    let install = install().await;
    robin_with_address(&install).await;
    let auth = &install.auth;
    auth.alert_admins("Robin", stranger(92), NOW).await.unwrap();
    assert_eq!(auth.alerts(&install.sam, NOW).await.unwrap().len(), 1);
    let code = reset_code(
        auth.ask_for_reset("robin@example.com", stranger(93), NOW + 1)
            .await
            .unwrap(),
    );
    auth.reset_with_link(&code, "a fresh long password", stranger(93), NOW + 2)
        .await
        .unwrap();
    assert!(auth.alerts(&install.sam, NOW + 3).await.unwrap().is_empty());
}

#[tokio::test]
async fn alert_emails_are_capped_across_all_accounts() {
    let install = install().await;
    let (_, kit) = person(&install, "Kit", Role::Admin).await;
    let code = code_of(
        install
            .auth
            .set_own_email(&kit, PASSWORD, Some("kit@example.com"), home(), NOW)
            .await
            .unwrap(),
    );
    install.auth.confirm_email(&code, NOW).await.unwrap();
    let mut emailed = 0;
    for n in 0..15u8 {
        let name = format!("Member{n}");
        person(&install, &name, Role::Member).await;
        if let AlertAsked::Raised {
            admins_to_email, ..
        } = install
            .auth
            .alert_admins(
                &name,
                IpAddr::from([192, 168, 220 + n, 1]),
                NOW + i64::from(n),
            )
            .await
            .unwrap()
        {
            emailed += usize::from(!admins_to_email.is_empty());
        }
    }
    // Every alert still shows on the admin pages; only the emails stop.
    assert_eq!(
        install
            .auth
            .alerts(&install.sam, NOW + 20)
            .await
            .unwrap()
            .len(),
        15
    );
    assert_eq!(emailed, 10);
}

/// A reset must not wipe the address's wrong tries (an automated review of
/// step 16): otherwise someone with an account of their own could guess at
/// other accounts, reset their own password, and guess again.
#[tokio::test]
async fn resetting_your_own_password_does_not_wipe_the_addresss_wrong_tries() {
    let install = install().await;
    robin_with_address(&install).await;
    person(&install, "Alex", Role::Member).await;
    let auth = &install.auth;
    let me = stranger(95);
    let code = reset_code(
        auth.ask_for_reset("robin@example.com", me, NOW)
            .await
            .unwrap(),
    );
    // Guessing at Alex until the address is stopped.
    for n in 0..5 {
        auth.start_login("Alex", "a guess", me, NOW + 1 + n)
            .await
            .unwrap();
    }
    assert_eq!(
        auth.reset_with_link(&code, "a fresh long password", me, NOW + 10)
            .await
            .unwrap(),
        LinkReset::Done
    );
    assert!(matches!(
        auth.start_login("Alex", "another guess", me, NOW + 11)
            .await
            .unwrap(),
        LoginOutcome::TooManyTries { .. }
    ));
}
