//! Invite links (f47, roadmap step 15): an admin makes a link, the person
//! chooses their own username and password. 2026-11-14: a link always
//! makes a User (the admin changes the rank afterwards), works once, and
//! lasts 1 day unless the admin picks up to 7. 2026-12-18: a link is
//! always for one person, the code is always made by Bottleship, and it has
//! an end; older invites that don't follow that keep working.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::IpAddr;

use bottleship::auth::{
    AdminSession, Auth, Event, GroupId, INVITE_DAYS_DEFAULT, INVITE_DAYS_MAX, InviteCheck,
    InviteEdit, InviteEdited, InviteEnd, InviteId, InviteLike, JoinOutcome, LoginOutcome,
    NEVER_EXPIRES, NewGroupOutcome, NewInvite, NewInviteOutcome, Rank, SecretKey, Session, limits,
};
use bottleship::config::Config;
use bottleship::db::Db;
use sha2::Digest;
use tempfile::TempDir;

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 24 * 60 * 60;
const PASSWORD: &str = "correct horse battery";
const ROBINS: &str = "robin's own password";

fn home() -> IpAddr {
    "192.168.1.20".parse().unwrap()
}

fn stranger(number: u8) -> IpAddr {
    IpAddr::from([192, 168, 104, number])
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

async fn invite(install: &Install, groups: Vec<GroupId>, days: u8) -> NewInvite {
    match install
        .auth
        .make_invite(&install.sam, groups, days, None, home(), NOW)
        .await
        .unwrap()
    {
        NewInviteOutcome::Made(made) => made,
        other => panic!("expected an invite, got {other:?}"),
    }
}

async fn join(install: &Install, code: &str, name: &str, at: i64) -> JoinOutcome {
    install
        .auth
        .join_with_invite(code, name, ROBINS, stranger(1), at)
        .await
        .unwrap()
}

async fn account_count(install: &Install) -> usize {
    install.auth.accounts(&install.sam).await.unwrap().len()
}

#[tokio::test]
async fn an_invite_makes_a_user_in_its_groups_who_is_signed_in() {
    let install = install().await;
    let NewGroupOutcome::Created(family) = install
        .auth
        .create_group(&install.sam, "Family", home(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected a group");
    };
    let made = invite(&install, vec![family], INVITE_DAYS_DEFAULT).await;
    assert_eq!(made.expires_at, NOW + DAY);

    let JoinOutcome::Joined(done) = join(&install, &made.code, "Robin", NOW + 60).await else {
        panic!("expected Robin to join");
    };
    assert!(matches!(done.session, Session::Member(_)));

    let robin = install
        .auth
        .accounts(&install.sam)
        .await
        .unwrap()
        .into_iter()
        .find(|account| account.username == "Robin")
        .unwrap();
    assert_eq!(robin.rank, Rank::User);
    assert_eq!(
        robin.groups.iter().map(|g| g.id).collect::<Vec<_>>(),
        [family]
    );
    // They chose their own password: nothing to change.
    assert!(!robin.must_change_password);
    assert!(matches!(
        install
            .auth
            .start_login("Robin", ROBINS, home(), NOW + 120)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));

    let log = install.auth.activity(&install.sam, None, 50).await.unwrap();
    for event in [Event::InviteMade, Event::InviteUsed] {
        assert!(
            log.iter().any(|entry| entry.event == Some(event)),
            "{event:?}"
        );
    }
}

#[tokio::test]
async fn an_invite_works_once() {
    let install = install().await;
    let made = invite(&install, Vec::new(), 1).await;
    assert!(matches!(
        join(&install, &made.code, "Robin", NOW).await,
        JoinOutcome::Joined(_)
    ));
    assert_eq!(
        join(&install, &made.code, "Alex", NOW + 1).await,
        JoinOutcome::NotValid
    );
    assert_eq!(account_count(&install).await, 2);
}

#[tokio::test]
async fn an_invite_lasts_its_days_and_no_longer() {
    let install = install().await;
    let one_day = invite(&install, Vec::new(), 1).await;
    assert_eq!(
        join(&install, &one_day.code, "Robin", NOW + DAY + 1).await,
        JoinOutcome::NotValid
    );
    let week = invite(&install, Vec::new(), INVITE_DAYS_MAX).await;
    assert_eq!(week.expires_at, NOW + 7 * DAY);
    assert!(matches!(
        join(&install, &week.code, "Alex", NOW + 6 * DAY).await,
        JoinOutcome::Joined(_)
    ));
}

#[tokio::test]
async fn invite_days_outside_1_to_7_are_refused() {
    let install = install().await;
    for days in [0, 8, 30] {
        assert_eq!(
            install
                .auth
                .make_invite(&install.sam, Vec::new(), days, None, home(), NOW)
                .await
                .unwrap(),
            NewInviteOutcome::DaysRefused,
            "{days} days"
        );
    }
}

#[tokio::test]
async fn a_cancelled_invite_is_refused_and_leaves_the_waiting_list() {
    let install = install().await;
    let made = invite(&install, Vec::new(), 1).await;
    let waiting = install
        .auth
        .waiting_invites(&install.sam, NOW)
        .await
        .unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, made.id);

    install
        .auth
        .cancel_invite(&install.sam, made.id, home(), NOW + 1)
        .await
        .unwrap();
    assert!(
        install
            .auth
            .waiting_invites(&install.sam, NOW + 2)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        join(&install, &made.code, "Robin", NOW + 3).await,
        JoinOutcome::NotValid
    );
    let log = install.auth.activity(&install.sam, None, 50).await.unwrap();
    assert!(
        log.iter()
            .any(|entry| entry.event == Some(Event::InviteCancelled))
    );
}

#[tokio::test]
async fn wrong_codes_are_refused_and_counted_but_never_stop_signing_in() {
    let install = install().await;
    let made = invite(&install, Vec::new(), 1).await;
    let per_address = limits().per_address.tries;
    for attempt in 0..per_address {
        assert_eq!(
            install
                .auth
                .join_with_invite(
                    &"ab".repeat(32),
                    "Robin",
                    ROBINS,
                    stranger(2),
                    NOW + i64::from(attempt)
                )
                .await
                .unwrap(),
            JoinOutcome::NotValid
        );
    }
    // That address can't try more links for now, even the real one...
    assert!(matches!(
        install
            .auth
            .join_with_invite(&made.code, "Robin", ROBINS, stranger(2), NOW + 30)
            .await
            .unwrap(),
        JoinOutcome::TooManyTries { .. }
    ));
    assert_eq!(account_count(&install).await, 1);
    // ...but 2026-11-15: wrong invite codes never stop anyone there
    // signing in (their count is their own).
    assert!(matches!(
        install
            .auth
            .start_login("Sam", PASSWORD, stranger(2), NOW + 31)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn opening_made_up_links_is_never_counted() {
    // A page elsewhere could make a browser open made-up links (as pictures,
    // say); that must not use up anyone's tries.
    let install = install().await;
    let made = invite(&install, Vec::new(), 1).await;
    let many = limits().per_address.tries * 3;
    for attempt in 0..many {
        assert_eq!(
            install
                .auth
                .check_invite(&"cd".repeat(32), stranger(5), NOW + i64::from(attempt))
                .await
                .unwrap(),
            bottleship::auth::InviteCheck::NotValid
        );
    }
    assert!(matches!(
        install
            .auth
            .start_login("Sam", PASSWORD, stranger(5), NOW + 100)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
    assert!(matches!(
        install
            .auth
            .join_with_invite(&made.code, "Robin", ROBINS, stranger(5), NOW + 101)
            .await
            .unwrap(),
        JoinOutcome::Joined(_)
    ));
}

/// Kit, a Co-Admin, signed in, for links made by someone other than Sam.
async fn co_admin_kit(install: &Install) -> (AdminSession, bottleship::auth::AccountId) {
    let bottleship::auth::NewAccountOutcome::Created(kit_id) = install
        .auth
        .create_account(
            &install.sam,
            "Kit",
            PASSWORD,
            bottleship::auth::Role::Admin,
            NOW,
        )
        .await
        .unwrap()
    else {
        panic!("expected Kit to be made");
    };
    let kit = match install
        .auth
        .start_login("Kit", PASSWORD, home(), NOW)
        .await
        .unwrap()
    {
        LoginOutcome::LoggedIn(done) => match done.session {
            Session::Admin(admin) => admin,
            other => panic!("expected an admin, got {other:?}"),
        },
        other => panic!("expected Kit to sign in, got {other:?}"),
    };
    (kit, kit_id)
}

async fn invite_by(install: &Install, admin: &AdminSession) -> NewInvite {
    match install
        .auth
        .make_invite(admin, Vec::new(), INVITE_DAYS_DEFAULT, None, home(), NOW)
        .await
        .unwrap()
    {
        NewInviteOutcome::Made(made) => made,
        other => panic!("expected an invite, got {other:?}"),
    }
}

#[tokio::test]
async fn a_link_ends_when_the_admin_who_made_it_is_removed() {
    let install = install().await;
    let (kit, kit_id) = co_admin_kit(&install).await;
    let made = invite_by(&install, &kit).await;
    let before = account_count(&install).await;
    assert_eq!(
        install
            .auth
            .delete_account(&install.sam, kit_id, home(), NOW)
            .await
            .unwrap(),
        bottleship::auth::AccountChange::Done
    );
    assert_eq!(
        install
            .auth
            .check_invite(&made.code, stranger(1), NOW + 1)
            .await
            .unwrap(),
        bottleship::auth::InviteCheck::NotValid
    );
    assert_eq!(
        join(&install, &made.code, "Robin", NOW + 1).await,
        JoinOutcome::NotValid
    );
    assert_eq!(account_count(&install).await, before - 1);
    assert!(
        install
            .auth
            .waiting_invites(&install.sam, NOW + 1)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_link_ends_when_the_admin_who_made_it_is_no_longer_an_admin() {
    let install = install().await;
    let (kit, kit_id) = co_admin_kit(&install).await;
    let made = invite_by(&install, &kit).await;
    assert_eq!(
        install
            .auth
            .set_rank(&install.sam, kit_id, Rank::User, home(), NOW)
            .await
            .unwrap(),
        bottleship::auth::AccountChange::Done
    );
    assert_eq!(
        join(&install, &made.code, "Robin", NOW + 1).await,
        JoinOutcome::NotValid
    );
    assert!(
        install
            .auth
            .waiting_invites(&install.sam, NOW + 1)
            .await
            .unwrap()
            .is_empty()
    );
    // A link from an admin who is still one keeps working.
    let sams = invite(&install, Vec::new(), 1).await;
    assert!(matches!(
        join(&install, &sams.code, "Robin", NOW + 2).await,
        JoinOutcome::Joined(_)
    ));
}

#[tokio::test]
async fn two_joins_with_one_link_make_one_account() {
    let install = install().await;
    let made = invite(&install, Vec::new(), 1).await;
    let (first, second) = tokio::join!(
        install
            .auth
            .join_with_invite(&made.code, "Robin", ROBINS, stranger(3), NOW),
        install
            .auth
            .join_with_invite(&made.code, "Alex", ROBINS, stranger(4), NOW),
    );
    let joined = [first.unwrap(), second.unwrap()]
        .into_iter()
        .filter(|outcome| matches!(outcome, JoinOutcome::Joined(_)))
        .count();
    assert_eq!(joined, 1);
    assert_eq!(account_count(&install).await, 2);
}

#[tokio::test]
async fn a_taken_name_or_weak_password_keeps_the_link_good() {
    let install = install().await;
    let made = invite(&install, Vec::new(), 1).await;
    assert_eq!(
        join(&install, &made.code, "sam", NOW).await,
        JoinOutcome::NameTaken
    );
    assert!(matches!(
        install
            .auth
            .join_with_invite(&made.code, "Robin", "short", stranger(1), NOW)
            .await
            .unwrap(),
        JoinOutcome::PasswordRefused(_)
    ));
    assert!(matches!(
        join(&install, &made.code, "Robin", NOW + 1).await,
        JoinOutcome::Joined(_)
    ));
}

#[tokio::test]
async fn only_the_fingerprint_of_an_invite_is_stored() {
    let install = install().await;
    let made = invite(&install, Vec::new(), 1).await;
    let code = made.code.clone();
    let found: i64 = install
        .db
        .call(move |connection| {
            connection.query_row(
                "SELECT COUNT(*) FROM invites WHERE CAST(code_hash AS TEXT) = ?1 OR hex(code_hash) = upper(?1)",
                [&code],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(found, 0);
}

#[tokio::test]
async fn opening_join_without_a_code_is_not_counted_as_a_wrong_try() {
    let install = install().await;
    let made = invite(&install, Vec::new(), 1).await;
    // Bare visits and cut-short links (a link preview, a copy-paste slip).
    for (number, code) in ["", "abc", &made.code[..4]]
        .iter()
        .cycle()
        .take(9)
        .enumerate()
    {
        assert_eq!(
            install
                .auth
                .check_invite(code, stranger(9), NOW + number as i64)
                .await
                .unwrap(),
            bottleship::auth::InviteCheck::NotACode
        );
    }
    assert!(matches!(
        install
            .auth
            .join_with_invite(&made.code, "Robin", ROBINS, stranger(9), NOW + 20)
            .await
            .unwrap(),
        JoinOutcome::Joined(_)
    ));
}

// ----- step 20: older invites for a whole club (f47) ------------------------

/// An invite that lets in `uses` people: the kind older versions could make
/// (new ones are always for one person), so it is made for one and then
/// widened in the database. Those keep working.
async fn club_invite(install: &Install, uses: u8) -> NewInvite {
    let mut made = invite(install, Vec::new(), 1).await;
    widen(install, made.id, uses).await;
    made.max_uses = i64::from(uses);
    made
}

async fn widen(install: &Install, id: InviteId, uses: u8) {
    install
        .db
        .call(move |db| {
            db.execute(
                "UPDATE invites SET max_uses = ?2 WHERE id = ?1",
                (id.get(), i64::from(uses)),
            )
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn an_invite_for_three_makes_three_accounts_and_not_a_fourth() {
    let install = install().await;
    let made = club_invite(&install, 3).await;
    for (turn, name) in ["Robin", "Alex", "Kit"].into_iter().enumerate() {
        let waiting = install
            .auth
            .waiting_invites(&install.sam, NOW)
            .await
            .unwrap();
        assert_eq!(waiting.len(), 1, "{name}");
        assert_eq!((waiting[0].uses, waiting[0].max_uses), (turn as i64, 3));
        assert!(
            matches!(
                join(&install, &made.code, name, NOW + 1).await,
                JoinOutcome::Joined(_)
            ),
            "{name}"
        );
    }
    assert_eq!(
        join(&install, &made.code, "Casey", NOW + 2).await,
        JoinOutcome::NotValid
    );
    assert_eq!(account_count(&install).await, 4);
    assert!(
        install
            .auth
            .waiting_invites(&install.sam, NOW + 3)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        install
            .auth
            .check_invite(&made.code, stranger(1), NOW + 3)
            .await
            .unwrap(),
        InviteCheck::NotValid
    );
}

#[tokio::test]
async fn a_new_invite_is_always_for_one_person() {
    let install = install().await;
    let made = invite(&install, Vec::new(), 3).await;
    assert_eq!(made.max_uses, 1);
    let waiting = install
        .auth
        .waiting_invites(&install.sam, NOW)
        .await
        .unwrap();
    assert_eq!((waiting[0].uses, waiting[0].max_uses), (0, 1));
    assert!(matches!(
        join(&install, &made.code, "Robin", NOW + 1).await,
        JoinOutcome::Joined(_)
    ));
    assert_eq!(
        join(&install, &made.code, "Alex", NOW + 2).await,
        JoinOutcome::NotValid
    );
}

#[tokio::test]
async fn joins_racing_for_the_last_uses_make_only_as_many_accounts_as_allowed() {
    for (uses, racers, accounts) in [(1u8, 2usize, 1usize), (2, 3, 2)] {
        let install = install().await;
        let made = club_invite(&install, uses).await;
        let mut tasks = Vec::new();
        for turn in 0..racers {
            let auth = install.auth.clone();
            let code = made.code.clone();
            tasks.push(tokio::spawn(async move {
                auth.join_with_invite(&code, &format!("Racer{turn}"), ROBINS, stranger(1), NOW + 1)
                    .await
                    .unwrap()
            }));
        }
        let mut joined = 0;
        for task in tasks {
            if matches!(task.await.unwrap(), JoinOutcome::Joined(_)) {
                joined += 1;
            }
        }
        assert_eq!(joined, accounts, "{uses} uses, {racers} racers");
        assert_eq!(account_count(&install).await, 1 + accounts);
    }
}

#[tokio::test]
async fn typed_codes_work_in_any_case_with_spaces_dashes_and_look_alikes() {
    let install = install().await;
    // 16 characters from the alphabet, in groups of four on screen.
    let made = club_invite(&install, 10).await;
    assert_eq!(made.code.len(), 16);
    assert!(made.code.chars().all(|c| c.is_ascii_alphanumeric()));
    let shown = bottleship::auth::invite_code_shown(&made.code);
    assert_eq!(shown.len(), 19);

    let lower_spaced = shown.to_lowercase().replace('-', " ");
    let look_alike = made.code.replace('0', "o").replace('1', "l").to_lowercase();
    for (turn, typed) in [shown.clone(), lower_spaced, look_alike, made.code.clone()]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            install
                .auth
                .check_invite(&typed, stranger(1), NOW)
                .await
                .unwrap(),
            InviteCheck::Good,
            "{typed}"
        );
        assert!(
            matches!(
                join(&install, &typed, &format!("Person{turn}"), NOW).await,
                JoinOutcome::Joined(_)
            ),
            "{typed}"
        );
    }
}

#[tokio::test]
async fn malformed_codes_are_not_codes_and_never_counted() {
    let install = install().await;
    let many = limits().per_address.tries * 3;
    for attempt in 0..many {
        for typed in ["", "7K3D-Q", "7K3D-Q9XA-M2PB-HT4!", "7K3D-Q9XA-M2PB-HT4C-1"] {
            assert_eq!(
                install
                    .auth
                    .check_typed_invite(typed, stranger(3), NOW + i64::from(attempt))
                    .await
                    .unwrap(),
                InviteCheck::NotACode,
                "{typed}"
            );
        }
    }
    // Not counted: a real code still works from that address.
    let made = club_invite(&install, 1).await;
    assert_eq!(
        install
            .auth
            .check_typed_invite(&made.code, stranger(3), NOW + 100)
            .await
            .unwrap(),
        InviteCheck::Good
    );
}

#[tokio::test]
async fn a_wrong_typed_code_counts_but_opening_a_wrong_link_does_not() {
    let install = install().await;
    let made = club_invite(&install, 1).await;
    let wrong = "7K3D-Q9XA-M2PB-HT4C";
    assert_ne!(made.code, "7K3DQ9XAM2PBHT4C");
    let per_address = limits().per_address.tries;
    // Opening is never counted.
    for attempt in 0..per_address * 2 {
        assert_eq!(
            install
                .auth
                .check_invite(wrong, stranger(4), NOW + i64::from(attempt))
                .await
                .unwrap(),
            InviteCheck::NotValid
        );
    }
    assert_eq!(
        install
            .auth
            .check_typed_invite(&made.code, stranger(4), NOW + 50)
            .await
            .unwrap(),
        InviteCheck::Good
    );
    // Typing is counted, until the address must wait.
    for attempt in 0..per_address {
        assert_eq!(
            install
                .auth
                .check_typed_invite(wrong, stranger(4), NOW + 100 + i64::from(attempt))
                .await
                .unwrap(),
            InviteCheck::NotValid
        );
    }
    assert!(matches!(
        install
            .auth
            .check_typed_invite(&made.code, stranger(4), NOW + 200)
            .await
            .unwrap(),
        InviteCheck::TooManyTries { .. }
    ));
}

#[tokio::test]
async fn a_link_made_before_step_20_still_joins() {
    let install = install().await;
    // The old kind: 64 hex letters, one use (the column's default).
    let old = "ab12".repeat(16);
    let fingerprint = sha2::Sha256::digest(old.as_bytes()).to_vec();
    let sam = install.auth.accounts(&install.sam).await.unwrap()[0].id;
    install
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO invites (code_hash, made_by, made_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4)",
                (fingerprint, sam.get(), NOW, NOW + DAY),
            )
        })
        .await
        .unwrap();
    assert!(matches!(
        join(&install, &old, "Robin", NOW + 1).await,
        JoinOutcome::Joined(_)
    ));
    assert_eq!(
        join(&install, &old, "Alex", NOW + 2).await,
        JoinOutcome::NotValid
    );
}

#[tokio::test]
async fn used_invites_say_who_joined_and_a_deleted_account_shows_as_nobody() {
    let install = install().await;
    let two = club_invite(&install, 2).await;
    let cancelled = club_invite(&install, 5).await;
    let run_out = club_invite(&install, 5).await;
    let JoinOutcome::Joined(first) = join(&install, &two.code, "Robin", NOW + 10).await else {
        panic!("expected Robin to join");
    };
    assert!(matches!(
        join(&install, &two.code, "Alex", NOW + 20).await,
        JoinOutcome::Joined(_)
    ));
    assert!(matches!(
        join(&install, &cancelled.code, "Kit", NOW + 30).await,
        JoinOutcome::Joined(_)
    ));
    install
        .auth
        .cancel_invite(&install.sam, cancelled.id, home(), NOW + 40)
        .await
        .unwrap();

    // After a day the third has run out; the first two are used up or
    // cancelled.
    let later = NOW + DAY + 100;
    let ended = install
        .auth
        .used_invites(&install.sam, later)
        .await
        .unwrap();
    assert_eq!(ended.len(), 3);
    let by_id = |id| ended.iter().find(|invite| invite.id == id).unwrap();
    assert_eq!(by_id(two.id).ended, InviteEnd::UsedUp);
    assert_eq!(by_id(cancelled.id).ended, InviteEnd::Cancelled);
    assert_eq!(by_id(run_out.id).ended, InviteEnd::RunOut);
    assert_eq!((by_id(two.id).uses, by_id(two.id).max_uses), (2, 2));
    assert_eq!(by_id(run_out.id).joins.len(), 0);
    let names: Vec<_> = by_id(two.id)
        .joins
        .iter()
        .map(|join| join.username.clone())
        .collect();
    assert_eq!(names, [Some("Robin".to_string()), Some("Alex".to_string())]);
    assert_eq!(by_id(two.id).made_by.as_deref(), Some("Sam"));

    // Delete Robin: the list shows nobody there, but still the time.
    let robin = first.session.account_id();
    assert_eq!(
        install
            .auth
            .delete_account(&install.sam, robin, home(), later)
            .await
            .unwrap(),
        bottleship::auth::AccountChange::Done
    );
    let ended = install
        .auth
        .used_invites(&install.sam, later)
        .await
        .unwrap();
    let joins = &ended
        .iter()
        .find(|invite| invite.id == two.id)
        .unwrap()
        .joins;
    assert_eq!(joins[0].username, None);
    assert_eq!(joins[0].used_at, NOW + 10);
    assert_eq!(joins[1].username.as_deref(), Some("Alex"));

    // Invites still waiting are not in the list; very old ones leave it.
    let waiting = club_invite(&install, 2).await;
    let ended = install
        .auth
        .used_invites(&install.sam, NOW + 100)
        .await
        .unwrap();
    assert!(ended.iter().all(|invite| invite.id != waiting.id));
    let months_on = NOW + 60 * DAY;
    assert!(
        install
            .auth
            .used_invites(&install.sam, months_on)
            .await
            .unwrap()
            .is_empty()
    );
}

/// `bottleship unblock` on the server lifts a block from taken names too, not only
/// from wrong passwords.
#[tokio::test]
#[expect(clippy::disallowed_methods, reason = "testing the server-only command")]
async fn the_server_command_lifts_an_invite_lock_out() {
    let install = install().await;
    let made = club_invite(&install, 3).await;
    let tries = bottleship::auth::invite_name_limit().tries;
    for attempt in 0..tries {
        install
            .auth
            .join_with_invite(
                &made.code,
                "sam",
                ROBINS,
                stranger(4),
                NOW + i64::from(attempt),
            )
            .await
            .unwrap();
    }
    assert!(matches!(
        join_from(&install, &made.code, "Robin", stranger(4), NOW + 30).await,
        JoinOutcome::TooManyTries { .. }
    ));
    assert_eq!(
        install
            .auth
            .unblock_from_server_shell(None, NOW + 31)
            .await
            .unwrap(),
        1
    );
    assert!(matches!(
        join_from(&install, &made.code, "Robin", stranger(4), NOW + 32).await,
        JoinOutcome::Joined(_)
    ));
}

async fn join_from(
    install: &Install,
    code: &str,
    name: &str,
    from: IpAddr,
    at: i64,
) -> JoinOutcome {
    install
        .auth
        .join_with_invite(code, name, ROBINS, from, at)
        .await
        .unwrap()
}

#[tokio::test]
async fn taken_names_with_a_good_code_are_counted_apart_and_never_stop_signing_in() {
    let install = install().await;
    let made = club_invite(&install, 3).await;
    let tries = bottleship::auth::invite_name_limit().tries;
    for attempt in 0..tries {
        assert_eq!(
            install
                .auth
                .join_with_invite(
                    &made.code,
                    "sam",
                    ROBINS,
                    stranger(3),
                    NOW + i64::from(attempt)
                )
                .await
                .unwrap(),
            JoinOutcome::NameTaken,
            "{attempt}"
        );
    }
    // The next one is refused, and so is a free name: the answer must not
    // say which names are taken once the address is over its count.
    for name in ["sam", "Robin"] {
        assert!(
            matches!(
                install
                    .auth
                    .join_with_invite(&made.code, name, ROBINS, stranger(3), NOW + 30)
                    .await
                    .unwrap(),
                JoinOutcome::TooManyTries { .. }
            ),
            "{name}"
        );
    }
    // Signing in is never stopped, and none of this used up the invite.
    assert!(matches!(
        install
            .auth
            .start_login("Sam", PASSWORD, stranger(3), NOW + 31)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
    let waiting = install
        .auth
        .waiting_invites(&install.sam, NOW + 31)
        .await
        .unwrap();
    assert_eq!((waiting[0].uses, waiting[0].max_uses), (0, 3));
    // Another address is not held back.
    assert!(matches!(
        join(&install, &made.code, "Robin", NOW + 32).await,
        JoinOutcome::Joined(_)
    ));
    // Fifteen minutes on, the address may try again.
    assert!(matches!(
        install
            .auth
            .join_with_invite(&made.code, "Alex", ROBINS, stranger(3), NOW + 20 * 60)
            .await
            .unwrap(),
        JoinOutcome::Joined(_)
    ));
}

#[tokio::test]
async fn unblocking_an_address_also_lifts_its_invite_lock_outs() {
    let install = install().await;
    let made = club_invite(&install, 3).await;
    // Wrong codes: five from one address.
    for attempt in 0..limits().per_address.tries {
        install
            .auth
            .join_with_invite(
                &"ab".repeat(32),
                "Robin",
                ROBINS,
                stranger(4),
                NOW + i64::from(attempt),
            )
            .await
            .unwrap();
    }
    // Taken names: twenty from another.
    for attempt in 0..bottleship::auth::invite_name_limit().tries {
        install
            .auth
            .join_with_invite(
                &made.code,
                "sam",
                ROBINS,
                stranger(5),
                NOW + i64::from(attempt),
            )
            .await
            .unwrap();
    }
    let blocked = install
        .auth
        .blocked_addresses(&install.sam, NOW + 30)
        .await
        .unwrap();
    let listed: Vec<&str> = blocked.iter().map(|b| b.address.as_str()).collect();
    assert_eq!(listed, ["192.168.104.4", "192.168.104.5"]);

    for (address, name) in [(stranger(4), "Robin"), (stranger(5), "Alex")] {
        assert!(
            install
                .auth
                .unblock_address(&install.sam, address, home(), NOW + 40)
                .await
                .unwrap()
        );
        assert!(
            matches!(
                install
                    .auth
                    .join_with_invite(&made.code, name, ROBINS, address, NOW + 41)
                    .await
                    .unwrap(),
                JoinOutcome::Joined(_)
            ),
            "{name}"
        );
    }
    assert!(
        install
            .auth
            .blocked_addresses(&install.sam, NOW + 42)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_cancelled_invite_that_was_partly_used_refuses_the_rest() {
    let install = install().await;
    let made = club_invite(&install, 3).await;
    assert!(matches!(
        join(&install, &made.code, "Robin", NOW + 1).await,
        JoinOutcome::Joined(_)
    ));
    let waiting = install
        .auth
        .waiting_invites(&install.sam, NOW + 2)
        .await
        .unwrap();
    install
        .auth
        .cancel_invite(&install.sam, waiting[0].id, home(), NOW + 3)
        .await
        .unwrap();
    assert_eq!(
        join(&install, &made.code, "Alex", NOW + 4).await,
        JoinOutcome::NotValid
    );
    assert_eq!(account_count(&install).await, 2);
}

#[tokio::test]
async fn everyone_joining_one_invite_is_a_user_in_its_groups() {
    let install = install().await;
    let NewGroupOutcome::Created(family) = install
        .auth
        .create_group(&install.sam, "Family", home(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected a group");
    };
    let made = invite(&install, vec![family], 1).await;
    widen(&install, made.id, 3).await;
    for name in ["Robin", "Alex", "Kit"] {
        assert!(matches!(
            join(&install, &made.code, name, NOW + 1).await,
            JoinOutcome::Joined(_)
        ));
    }
    let accounts = install.auth.accounts(&install.sam).await.unwrap();
    for name in ["Robin", "Alex", "Kit"] {
        let account = accounts.iter().find(|a| a.username == name).unwrap();
        assert_eq!(account.rank, Rank::User, "{name}");
        assert_eq!(
            account.groups.iter().map(|g| g.id).collect::<Vec<_>>(),
            [family],
            "{name}"
        );
    }
}

#[tokio::test]
async fn a_club_invite_stops_when_its_maker_is_demoted_midway() {
    let install = install().await;
    let (kit, kit_id) = co_admin_kit(&install).await;
    let made = invite_by(&install, &kit).await;
    widen(&install, made.id, 3).await;
    assert!(matches!(
        join(&install, &made.code, "Robin", NOW + 1).await,
        JoinOutcome::Joined(_)
    ));
    install
        .auth
        .set_rank(&install.sam, kit_id, Rank::User, home(), NOW + 2)
        .await
        .unwrap();
    assert_eq!(
        join(&install, &made.code, "Alex", NOW + 3).await,
        JoinOutcome::NotValid
    );
    // Robin's account stays; the unused uses are gone.
    assert_eq!(account_count(&install).await, 3);
    // The list says why it ended: not time, but its maker.
    let ended = install
        .auth
        .used_invites(&install.sam, NOW + 4)
        .await
        .unwrap();
    let this = ended.iter().find(|invite| invite.id == made.id).unwrap();
    assert_eq!(this.ended, InviteEnd::MakerNotAdmin);
    assert_eq!(this.uses, 1);
}

/// Rules to agree to (Task 19): with rules set, no account is made without
/// the tick for the current version, the invite is not used up by a refusal,
/// and the agreement is kept with the account.
#[tokio::test]
async fn join_rules_need_the_current_version_ticked() {
    let install = install().await;
    install
        .db
        .call(|db| bottleship::welcome_rules::set(db, "About.", "Be kind.").map(|_| ()))
        .await
        .unwrap();
    let made = invite(&install, Vec::new(), 3).await;
    let before = account_count(&install).await;
    for ticked in [None, Some(0), Some(2)] {
        let outcome = install
            .auth
            .join_agreeing(&made.code, "Robin", ROBINS, ticked, stranger(1), NOW + 1)
            .await
            .unwrap();
        assert_eq!(outcome, JoinOutcome::RulesNotAgreed, "{ticked:?}");
    }
    // The plain call (no tick) is refused the same way.
    assert_eq!(
        join(&install, &made.code, "Robin", NOW + 2).await,
        JoinOutcome::RulesNotAgreed
    );
    assert_eq!(account_count(&install).await, before);
    let uses: i64 = install
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM invite_uses", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(uses, 0, "a refusal does not use the invite up");

    let outcome = install
        .auth
        .join_agreeing(&made.code, "Robin", ROBINS, Some(1), stranger(1), NOW + 3)
        .await
        .unwrap();
    assert!(matches!(outcome, JoinOutcome::Joined(_)), "{outcome:?}");
    let kept: (String, i64, i64) = install
        .db
        .read(|db| {
            db.query_row(
                "SELECT a.username, g.version, g.agreed_at FROM join_agreements g
                   JOIN accounts a ON a.id = g.account_id",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
        })
        .await
        .unwrap();
    assert_eq!(kept, ("Robin".to_string(), 1, NOW + 3));
}

// ----- Stage 5: one person, a made code, 1 to 7 days (2026-12-18) --------

/// An invite as older versions could make one: its own typed code (here the
/// fingerprint of `code` as it is read, as stored), a time, and a number of people (0 for no
/// limit). Returns its id.
async fn legacy_invite(install: &Install, code: &str, expires_at: i64, max_uses: i64) -> InviteId {
    // Stored as it was read: capitals, O as 0, I and L as 1.
    let read: String = code
        .to_ascii_uppercase()
        .chars()
        .map(|letter| match letter {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect();
    let fingerprint = sha2::Sha256::digest(read.as_bytes()).to_vec();
    let id: i64 = install
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO invites (code_hash, made_by, made_at, expires_at, max_uses)
                 VALUES (?1, (SELECT id FROM accounts ORDER BY id LIMIT 1), ?2, ?3, ?4)",
                (&fingerprint, NOW, expires_at, max_uses),
            )?;
            Ok(db.last_insert_rowid())
        })
        .await
        .unwrap();
    InviteId::new(id)
}

#[tokio::test]
async fn an_older_typed_code_no_longer_opens_anything() {
    // Admins can't choose their own code any more, and no release ever let
    // them: a short code is not looked up at all, so it can't be guessed at.
    let install = install().await;
    legacy_invite(&install, "FAMILY30", NOW + 7 * DAY, 1).await;
    for typed in ["FAMILY30", "family30", "Fam-Ily-30", "FAM11Y30"] {
        assert_eq!(
            install
                .auth
                .check_typed_invite(typed, stranger(5), NOW + 1)
                .await
                .unwrap(),
            InviteCheck::NotACode,
            "{typed}"
        );
    }
    assert!(matches!(
        join(&install, "family30", "Robin", NOW + 2).await,
        JoinOutcome::NotValid
    ));
}

#[tokio::test]
async fn an_older_link_with_no_end_or_no_limit_no_longer_opens() {
    let install = install().await;
    let NewInviteOutcome::Made(made) = install
        .auth
        .make_invite(&install.sam, Vec::new(), 5, None, home(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected an invite");
    };
    let set = |max_uses: i64, expires_at: i64| {
        let id = made.id.get();
        install.db.call(move |db| {
            db.execute(
                "UPDATE invites SET max_uses = ?1, expires_at = ?2 WHERE id = ?3",
                (max_uses, expires_at, id),
            )
        })
    };
    let check = || {
        install
            .auth
            .check_typed_invite(&made.code, stranger(6), NOW + 1)
    };
    // As made: one person, five days. It opens.
    assert_eq!(check().await.unwrap(), InviteCheck::Good);
    // No limit on people, or no end: older links of those kinds do not open.
    set(0, NOW + 5 * DAY).await.unwrap();
    assert_eq!(check().await.unwrap(), InviteCheck::NotValid);
    set(1, NEVER_EXPIRES).await.unwrap();
    assert_eq!(check().await.unwrap(), InviteCheck::NotValid);
    // And joining with one is refused the same way.
    assert!(matches!(
        join(&install, &made.code, "Robin", NOW + 2).await,
        JoinOutcome::NotValid
    ));
    set(1, NOW + 5 * DAY).await.unwrap();
    assert_eq!(check().await.unwrap(), InviteCheck::Good);
}

#[tokio::test]
async fn an_invite_can_be_read_back_to_make_another_like_it() {
    let install = install().await;
    let NewInviteOutcome::Made(made) = install
        .auth
        .make_invite(&install.sam, Vec::new(), 5, Some(90), home(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected an invite");
    };
    let like = install
        .auth
        .invite_like(&install.sam, made.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        like,
        InviteLike {
            days: 5,
            access_days: Some(90),
            groups: Vec::new(),
            set_id: None,
        }
    );
    // An older link that is open longer than a week, or has no end, comes
    // back as the safest choices the form still offers.
    let month = legacy_invite(&install, "MONTHLINK", NOW + 30 * DAY, 1).await;
    let open = legacy_invite(&install, "OPENLINK2", NEVER_EXPIRES, 2).await;
    let like_of = |id| install.auth.invite_like(&install.sam, id);
    let month_like = like_of(month).await.unwrap().unwrap();
    let open_like = like_of(open).await.unwrap().unwrap();
    assert_eq!(month_like.days, INVITE_DAYS_MAX);
    assert_eq!(open_like.days, INVITE_DAYS_DEFAULT);
}

#[tokio::test]
async fn a_waiting_invite_can_be_changed_but_not_who_may_use_it() {
    let install = install().await;
    let made = club_invite(&install, 3).await;
    let edit = |days, access_days| InviteEdit {
        groups: Vec::new(),
        days,
        access_days,
    };
    let change = |edit| {
        install
            .auth
            .edit_invite(&install.sam, made.id, edit, home(), NOW + 1)
    };
    // One person joins; the rest of the older invite's places stay as they were.
    let code = made.code.clone();
    join(&install, &code, "robin", NOW).await;
    assert_eq!(
        change(edit(8, None)).await.unwrap(),
        InviteEdited::DaysRefused
    );
    assert_eq!(
        change(edit(0, None)).await.unwrap(),
        InviteEdited::DaysRefused
    );
    assert_eq!(
        change(edit(2, Some(0))).await.unwrap(),
        InviteEdited::AccessRefused
    );
    assert_eq!(change(edit(5, Some(60))).await.unwrap(), InviteEdited::Done);
    let like = install
        .auth
        .invite_like(&install.sam, made.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((like.days, like.access_days), (5, Some(60)));
    let waiting = install
        .auth
        .waiting_invites(&install.sam, NOW + 2)
        .await
        .unwrap();
    assert_eq!((waiting[0].uses, waiting[0].max_uses), (1, 3));
    // A second person can still join.
    assert!(matches!(
        join(&install, &code, "blake", NOW + 2).await,
        JoinOutcome::Joined(_)
    ));
    // A cancelled invite can't be changed.
    install
        .auth
        .cancel_invite(&install.sam, made.id, home(), NOW + 3)
        .await
        .unwrap();
    assert_eq!(change(edit(2, None)).await.unwrap(), InviteEdited::Gone);
}
