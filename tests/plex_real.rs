//! The real plex.tv, read only. Run by hand, with two real tokens in the
//! environment (never printed, never written down):
//!
//! ```sh
//! BOTTLESHIP_TEST_PLEX_OWNER_TOKEN=$(cat <owner token file>) \
//! BOTTLESHIP_TEST_PLEX_FRIEND_TOKEN=$(cat <a friend's token file>) \
//! BOTTLESHIP_TEST_PLEX_SERVER_NAME=<the server's name> \
//! BOTTLESHIP_TEST_PLEX_FRIEND_NAME=<the friend's Plex username> \
//! cargo test --locked --test plex_real -- --ignored
//! ```
//!
//! (`BOTTLESHIP_TEST_PLEX_CLIENT_ID` may also name a client id to send.) Nothing
//! is changed on the Plex account, and no names or emails are printed: only
//! counts, and whether the friend is there.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use bottleship::auth::{Auth, SecretKey};
use bottleship::config::Config;
use bottleship::plex::Plex;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name} to run this test"))
}

#[tokio::test]
#[ignore = "talks to the real plex.tv; needs real tokens in the environment"]
async fn the_real_plex_tv_answers_as_bottleship_expects() {
    let owner_token = env("BOTTLESHIP_TEST_PLEX_OWNER_TOKEN");
    let friend_token = env("BOTTLESHIP_TEST_PLEX_FRIEND_TOKEN");
    let server_name = env("BOTTLESHIP_TEST_PLEX_SERVER_NAME");
    let friend_name = env("BOTTLESHIP_TEST_PLEX_FRIEND_NAME");

    let folder = tempfile::tempdir().unwrap();
    let db = bottleship::db::open(&Config::with_data_dir(folder.path()))
        .await
        .unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    // The real plex.tv, over https with this computer's trusted certificates.
    let plex = Plex::new(db.clone(), auth.plex_sealer());
    if let Ok(client_id) = std::env::var("BOTTLESHIP_TEST_PLEX_CLIENT_ID") {
        let client_id = client_id.trim().to_string();
        db.call(move |connection| {
            connection.execute(
                "INSERT OR REPLACE INTO plex_settings (id, client_id) VALUES (1, ?1)",
                [client_id],
            )
        })
        .await
        .unwrap();
    }

    // Connecting: the owner's servers, and choosing theirs.
    plex.save_owner_token(&owner_token).await.unwrap();
    let servers = plex.owned_servers().await.unwrap();
    println!("the owner owns {} server(s)", servers.len());
    let server = servers
        .iter()
        .find(|server| server.name == server_name)
        .expect("the owner's server is listed");
    let chosen = plex.choose_server(&server.id).await.unwrap();
    assert_eq!(chosen.name, server_name);
    assert!(plex.is_connected().await);
    let (owner, _) = plex.check().await.unwrap();
    println!("the owner's Plex id is {}", owner.id);

    // The friends list (XML) parses, and the friend is in it.
    let people = plex.shared_people().await.unwrap();
    println!("the server is shared with {} people", people.len());
    assert!(!people.is_empty());
    let in_list = people
        .iter()
        .find(|person| person.username == friend_name)
        .expect("the friend is in the list");

    // The friend's own token: who they are (the same number as in the list)
    // and that the server is among theirs, not owned by them.
    let who = plex.who(&friend_token).await.unwrap();
    assert_eq!(who.username, friend_name);
    assert_eq!(who.id, in_list.id);
    assert!(
        plex.can_use_server(&friend_token, &chosen.id)
            .await
            .unwrap()
    );
    // The owner can use it too, and a made-up server is nobody's.
    assert!(plex.can_use_server(&owner_token, &chosen.id).await.unwrap());
    assert!(
        !plex
            .can_use_server(&friend_token, "0000000000000000000000000000000000000000")
            .await
            .unwrap()
    );
    println!("the friend can use the server: yes");
}
