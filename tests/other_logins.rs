//! Other logins and linked accounts (roadmap step 19, f56 and f57): who a
//! sign-in service may let in, and adding and removing ways into an
//! account. The service itself (tokens, PKCE, state, nonce) is tested in
//! `src/oidc/tests.rs`, and for real against Pocket ID on dev-box.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::IpAddr;

use bottleship::auth::{
    Auth, FRESH_SIGN_IN_SECONDS, FirstPassword, LinkOutcome, LoginOutcome, Proof, ProviderLogin,
    SecretKey, Session, UnlinkOutcome, UserSession,
};
use bottleship::config::Config;
use bottleship::oidc::{Finished, Person, Provider};

const NOW: i64 = 1_800_000_000;
const FROM: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 20));
const PASSWORD: &str = "correct horse battery";

async fn auth() -> (Auth, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let db = bottleship::db::open(&Config::with_data_dir(folder.path()))
        .await
        .unwrap();
    let auth = Auth::new(db, SecretKey::random().unwrap());
    auth.create_first_admin("Sam", PASSWORD, NOW).await.unwrap();
    (auth, folder)
}

fn provider(new_people: bool, domains: &[&str]) -> Provider {
    Provider {
        id: 7,
        issuer: "https://auth.example.com".into(),
        client_id: "bottleship".into(),
        label: "AuthPortal".into(),
        new_people,
        email_domains: domains.iter().map(|d| d.to_string()).collect(),
        last_problem: None,
    }
}

fn finished(provider: Provider, subject: &str, name: &str, email: Option<&str>) -> Finished {
    Finished {
        provider,
        account_id: None,
        person: Person {
            subject: subject.into(),
            username: Some(name.into()),
            confirmed_email: email.map(str::to_string),
        },
    }
}

/// Signs pia in through the service, letting new people in.
async fn pia(auth: &Auth, now: i64) -> (UserSession, String) {
    let outcome = auth
        .finish_provider_login(
            &finished(provider(true, &[]), "sub-pia", "pia", None),
            FROM,
            now,
        )
        .await
        .unwrap();
    let ProviderLogin::Login(LoginOutcome::LoggedIn(done)) = outcome else {
        panic!("{outcome:?}");
    };
    let Session::Member(who) = done.session else {
        panic!("not a member");
    };
    (who, done.token)
}

#[tokio::test]
async fn new_people_only_when_the_admin_allows_and_by_email_domain() {
    let (auth, _folder) = auth().await;
    let try_with = |provider: Provider, email: Option<&'static str>| {
        let auth = auth.clone();
        async move {
            auth.finish_provider_login(&finished(provider, "sub-1", "kit", email), FROM, NOW)
                .await
                .unwrap()
        }
    };
    assert_eq!(
        try_with(provider(false, &[]), Some("kit@example.com")).await,
        ProviderLogin::NotLinked
    );
    assert_eq!(
        try_with(provider(true, &["family.org"]), Some("kit@example.com")).await,
        ProviderLogin::NotAllowed
    );
    // No confirmed email: no way to tell, so no.
    assert_eq!(
        try_with(provider(true, &["example.com"]), None).await,
        ProviderLogin::NotAllowed
    );
    assert!(matches!(
        try_with(
            provider(true, &["EXAMPLE.com", "family.org"]),
            Some("kit@Example.COM")
        )
        .await,
        ProviderLogin::Login(LoginOutcome::LoggedIn(_))
    ));
    // Linked now: the same person gets in even after new people are turned
    // off, and is the same account.
    assert!(matches!(
        try_with(provider(false, &[]), None).await,
        ProviderLogin::Login(LoginOutcome::LoggedIn(_))
    ));
}

#[tokio::test]
async fn names_are_never_linked_by_name() {
    let (auth, _folder) = auth().await;
    // "Sam" is the admin; someone at the service called "sam" gets nothing.
    let outcome = auth
        .finish_provider_login(
            &finished(provider(true, &[]), "sub-2", "sam", None),
            FROM,
            NOW,
        )
        .await
        .unwrap();
    assert_eq!(outcome, ProviderLogin::NameTaken);
    // A look-alike ("Ѕam" with a Cyrillic letter) is refused too.
    let outcome = auth
        .finish_provider_login(
            &finished(provider(true, &[]), "sub-3", "S\u{0430}m", None),
            FROM,
            NOW,
        )
        .await
        .unwrap();
    assert!(
        matches!(outcome, ProviderLogin::BadName | ProviderLogin::NameTaken),
        "{outcome:?}"
    );
    // No name at all, and no email to take one from.
    let mut nameless = finished(provider(true, &[]), "sub-4", "", None);
    nameless.person.username = None;
    let outcome = auth
        .finish_provider_login(&nameless, FROM, NOW)
        .await
        .unwrap();
    assert_eq!(outcome, ProviderLogin::BadName);
}

#[tokio::test]
async fn ways_in_are_added_proved_and_never_all_removed() {
    let (auth, _folder) = auth().await;
    let (who, token) = pia(&auth, NOW).await;
    let ways = auth.ways_in(&who).await.unwrap();
    assert!(!ways.has_password);
    assert!(ways.has("provider:7"));
    assert_eq!(ways.count(), 1);

    // No password: a sign-in in the last 10 minutes is the proof.
    assert_eq!(
        auth.prove_it_is_you(&who, &token, "", FROM, NOW + 60)
            .await
            .unwrap(),
        Proof::Proved
    );
    assert_eq!(
        auth.prove_it_is_you(&who, &token, "", FROM, NOW + FRESH_SIGN_IN_SECONDS)
            .await
            .unwrap(),
        Proof::SignInAgain
    );

    // The last way in can't go.
    assert_eq!(
        auth.remove_way_in(&who, "provider:7", FROM, NOW)
            .await
            .unwrap(),
        UnlinkOutcome::LastWay
    );

    // Jellyfin added; again: already there; someone else's Jellyfin: taken.
    let id = who.account_id();
    assert_eq!(
        auth.add_way_in(id, "jellyfin", "jf-1", FROM, NOW)
            .await
            .unwrap(),
        LinkOutcome::Linked
    );
    assert_eq!(
        auth.add_way_in(id, "jellyfin", "jf-1", FROM, NOW)
            .await
            .unwrap(),
        LinkOutcome::AlreadyYours
    );
    assert_eq!(
        auth.add_way_in(id, "jellyfin", "jf-other", FROM, NOW)
            .await
            .unwrap(),
        LinkOutcome::AlreadyYours,
        "one Jellyfin per account"
    );
    let (kit, _) = {
        let outcome = auth
            .finish_provider_login(
                &finished(provider(true, &[]), "sub-kit", "kit", None),
                FROM,
                NOW,
            )
            .await
            .unwrap();
        let ProviderLogin::Login(LoginOutcome::LoggedIn(done)) = outcome else {
            panic!();
        };
        let Session::Member(kit) = done.session else {
            panic!();
        };
        (kit, done.token)
    };
    assert_eq!(
        auth.add_way_in(kit.account_id(), "jellyfin", "jf-1", FROM, NOW)
            .await
            .unwrap(),
        LinkOutcome::TakenByOther
    );

    // Now two ways: one can go.
    assert_eq!(
        auth.remove_way_in(&who, "jellyfin", FROM, NOW)
            .await
            .unwrap(),
        UnlinkOutcome::Removed
    );
    assert_eq!(
        auth.remove_way_in(&who, "jellyfin", FROM, NOW)
            .await
            .unwrap(),
        UnlinkOutcome::NotFound
    );
}

#[tokio::test]
async fn a_first_password_needs_a_fresh_sign_in_then_is_the_proof() {
    let (auth, _folder) = auth().await;
    let (who, token) = pia(&auth, NOW).await;
    assert_eq!(
        auth.set_first_password(
            &who,
            &token,
            "pia's long password",
            FROM,
            NOW + FRESH_SIGN_IN_SECONDS
        )
        .await
        .unwrap(),
        FirstPassword::SignInAgain
    );
    assert!(matches!(
        auth.set_first_password(&who, &token, "short", FROM, NOW + 5)
            .await
            .unwrap(),
        FirstPassword::Refused(_)
    ));
    assert_eq!(
        auth.set_first_password(&who, &token, "pia's long password", FROM, NOW + 5)
            .await
            .unwrap(),
        FirstPassword::Set
    );
    assert_eq!(
        auth.set_first_password(&who, &token, "another long password", FROM, NOW + 6)
            .await
            .unwrap(),
        FirstPassword::HasOne
    );
    let ways = auth.ways_in(&who).await.unwrap();
    assert!(ways.has_password && ways.count() == 2);

    // With a password, the password is the proof, however old the sign-in.
    let later = NOW + 3600;
    assert_eq!(
        auth.prove_it_is_you(&who, &token, "wrong one", FROM, later)
            .await
            .unwrap(),
        Proof::WrongPassword
    );
    assert_eq!(
        auth.prove_it_is_you(&who, &token, "pia's long password", FROM, later)
            .await
            .unwrap(),
        Proof::Proved
    );
    // And Bottleship's own form works for her now.
    assert!(matches!(
        auth.start_login("pia", "pia's long password", FROM, later)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
    // The service way in can go now; the password stays.
    assert_eq!(
        auth.remove_way_in(&who, "provider:7", FROM, later)
            .await
            .unwrap(),
        UnlinkOutcome::Removed
    );
    assert_eq!(
        auth.prove_it_is_you(&who, &token, "pia's long password", FROM, later)
            .await
            .unwrap(),
        Proof::Proved
    );
}

// ----- time-limited access (#315) ---------------------------------------------

/// Sam, signed in as the admin, to lock people.
async fn sam(auth: &Auth) -> bottleship::auth::AdminSession {
    match auth
        .start_login("Sam", PASSWORD, FROM, NOW + 1)
        .await
        .unwrap()
    {
        LoginOutcome::LoggedIn(done) => match done.session {
            Session::Admin(admin) => admin,
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_member_whose_time_is_up_is_refused_by_a_sign_in_service_after_it_vouches() {
    let (auth, _folder) = auth().await;
    let admin = sam(&auth).await;
    let (_, token) = pia(&auth, NOW + 2).await;
    let pia_id = auth
        .accounts(&admin)
        .await
        .unwrap()
        .into_iter()
        .find(|account| account.username == "pia")
        .unwrap()
        .id;
    assert_eq!(
        auth.change_access(
            &admin,
            pia_id,
            bottleship::auth::AccessAction::LockNow,
            FROM,
            NOW + 3,
        )
        .await
        .unwrap(),
        bottleship::auth::AccountChange::Done
    );
    // The sign-in that was open is gone.
    assert_eq!(auth.session_for_token(&token, NOW + 4).await.unwrap(), None);

    // The service vouches for the person: the plain refusal, no new account.
    let outcome = auth
        .finish_provider_login(
            &finished(provider(true, &[]), "sub-pia", "pia", None),
            FROM,
            NOW + 5,
        )
        .await
        .unwrap();
    assert_eq!(outcome, ProviderLogin::Login(LoginOutcome::AccessEnded));
    assert_eq!(auth.accounts(&admin).await.unwrap().len(), 2);
    let log = auth.activity(&admin, None, 50).await.unwrap();
    assert_eq!(
        log.iter()
            .filter(|entry| entry.event == Some(bottleship::auth::Event::SignInRefusedAccessEnded))
            .count(),
        1
    );
    // Someone the service vouches for who has no account here still learns
    // nothing about anyone else's: not linked, as ever.
    let stranger = auth
        .finish_provider_login(
            &finished(provider(false, &[]), "sub-other", "other", None),
            FROM,
            NOW + 6,
        )
        .await
        .unwrap();
    assert_eq!(stranger, ProviderLogin::NotLinked);
}

/// #315: adding a sign-in service to an account whose time ran out (the
/// `login_waits.account_id` finish) links nothing, even when the request
/// began before the end passed.
#[tokio::test]
async fn adding_a_service_to_an_ended_account_links_nothing() {
    let (auth, _folder) = auth().await;
    let admin = sam(&auth).await;
    let (who, _) = pia(&auth, NOW + 2).await;
    assert_eq!(
        auth.change_access(
            &admin,
            who.account_id(),
            bottleship::auth::AccessAction::LockNow,
            FROM,
            NOW + 3,
        )
        .await
        .unwrap(),
        bottleship::auth::AccountChange::Done
    );
    let outcome = auth
        .add_way_in(who.account_id(), "provider:8", "sub-new", FROM, NOW + 4)
        .await
        .unwrap();
    assert_eq!(outcome, LinkOutcome::Gone);
    // Not locked: the same call links.
    let (auth, _folder) = self::auth().await;
    let (who, _) = pia(&auth, NOW + 2).await;
    assert_eq!(
        auth.add_way_in(who.account_id(), "provider:8", "sub-new", FROM, NOW + 4)
            .await
            .unwrap(),
        LinkOutcome::Linked
    );
}
