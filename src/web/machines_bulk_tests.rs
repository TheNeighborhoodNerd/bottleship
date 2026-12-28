#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::machines::bulk::Run;

fn container(name: &str, protected: bool) -> Container {
    Container {
        oom_killed: false,
        pod: None,
        name: name.into(),
        image: "registry.example.com/app:1".into(),
        state: "running".into(),
        status: "Up 2 hours".into(),
        health: None,
        ports: Vec::new(),
        protected,
        labels: Vec::new(),
    }
}

#[test]
fn protected_containers_have_no_tick_box() {
    let shown = pick_box(FORM, "machine-1", &container("jellyfin", false), false).into_string();
    assert!(shown.contains("value=\"machine-1/jellyfin\""), "{shown}");
    assert!(shown.contains("Select jellyfin"));
    assert!(shown.contains(&format!("form=\"{FORM}\"")));
    assert!(!shown.contains("checked"));
    let protected = pick_box(FORM, "machine-1", &container("ghostship", true), true).into_string();
    // A lock instead, which says why.
    assert!(!protected.contains("<input"), "{protected}");
    assert!(protected.contains("#lock") && protected.contains(words::BULK_PROTECTED));
    let bad = pick_box(FORM, "machine-1", &container("../x", false), true).into_string();
    assert!(!bad.contains("<input"), "{bad}");
    assert!(bad.contains(words::BULK_NAME_NOT_SENT));
}

#[test]
fn select_all_shown_ticks_the_boxes() {
    let ticked = pick_box(FORM, "machine-1", &container("web", false), true).into_string();
    assert!(ticked.contains("checked"));
    assert_eq!(
        with_all("/machines?tab=containers&show=running"),
        "/machines?tab=containers&show=running&all=1"
    );
    assert_eq!(with_all("/machines"), "/machines?all=1");
}

#[test]
fn the_bar_offers_update_only_when_allowed() {
    let with = head_actions(true, false, "containers").into_string();
    assert!(with.contains("value=\"update\""));
    assert!(with.contains(ADMIN_MACHINES_BULK));
    // Kill is last, apart from Stop and Restart.
    let kill = with.find("value=\"kill\"");
    assert!(kill.is_some() && kill > with.find("value=\"update\""));
    let without = head_actions(false, true, "containers").into_string();
    assert!(!without.contains("value=\"update\""));
}

#[test]
fn what_stops_a_container_can_ask_first() {
    let bar = head_actions(true, false, "containers").into_string();
    for (word, asks) in [
        (words::BULK_START, false),
        (words::BULK_STOP, true),
        (words::BULK_RESTART, true),
        (words::BULK_RESUME, false),
        (words::BULK_UPDATE, true),
        (words::BULK_KILL, true),
    ] {
        let said = ["data-ask=\"", &words::bulk_ask(word), "\""].concat();
        assert_eq!(bar.contains(&said), asks, "{word}");
    }
}

#[test]
fn refusals_show_ghostships_words() {
    let run = Run {
        token: "t".into(),
        job: crate::machines::bulk::Job::Act(ContainerAction::Restart),
        told: Vec::new(),
        back: None,
        items: vec![
            (
                "m".into(),
                "web".into(),
                ItemState::Refused("this host doesn't allow \"restart\"".into()),
            ),
            ("m".into(), "db".into(), ItemState::Waiting),
        ],
        names: [("m".to_string(), "media-box".to_string())]
            .into_iter()
            .collect(),
        started: 0,
    };
    let list = run_list(&run).into_string();
    assert!(list.contains("media-box"));
    assert!(list.contains(words::BULK_REFUSED));
    assert!(
        list.contains("doesn&#39;t allow") || list.contains("doesn't allow"),
        "{list}"
    );
    assert!(list.contains(words::BULK_WAITING));
}

/// #684: one reason for every row is said once, and a long message keeps its
/// whole text behind a fold.
#[test]
fn a_long_refusal_is_short_in_the_row_and_whole_behind_the_fold() {
    let long = [
        "can't reach systemd at unix:path=/run/bus: ",
        &"x".repeat(200),
    ]
    .concat();
    let run = |second: ItemState| crate::machines::bulk::Run {
        token: "t".into(),
        job: crate::machines::bulk::Job::Act(ContainerAction::Restart),
        told: Vec::new(),
        back: None,
        items: vec![
            ("m".into(), "web".into(), ItemState::Refused(long.clone())),
            ("m".into(), "db".into(), second),
        ],
        names: Default::default(),
        started: 0,
    };

    let alike = run_list(&run(ItemState::Refused(long.clone()))).into_string();
    assert_eq!(alike.matches(&long).count(), 1, "{alike}");
    assert_eq!(alike.matches(words::BULK_DETAILS).count(), 1, "{alike}");
    assert!(alike.contains("All 2 were refused"), "{alike}");

    let apart = run_list(&run(ItemState::Waiting)).into_string();
    assert!(!apart.contains("All 2 were refused"), "{apart}");
    assert_eq!(apart.matches(words::BULK_DETAILS).count(), 1, "{apart}");
    assert!(apart.contains("data-keep=\"m/web\""), "{apart}");
}

#[test]
fn the_way_back_never_leaves_the_site() {
    use crate::web::pages::containers_section::list_address;
    let list = "/containers?part=containers";
    let long = ["/containers?q=", &"a".repeat(4000)].concat();
    for (asked, goes) in [
        (
            "/containers?part=containers&q=arr",
            "/containers?part=containers&q=arr",
        ),
        ("/containers/changes?list=x", "/containers/changes?list=x"),
        ("updates", "/machines?tab=updates"),
        ("https://evil.example/containers", list),
        ("//evil.example/containers", list),
        ("/\\evil.example/containers", list),
        ("javascript:alert(1)", list),
        ("/containers?q=a\nb", list),
        ("/account", list),
        (long.as_str(), list),
        ("", list),
    ] {
        assert_eq!(back_address(asked), goes, "{asked}");
    }
    for (here, shown) in [
        (
            "/containers?part=containers&answer=abc&q=x&all=1",
            "/containers?part=containers&q=x",
        ),
        ("https://evil.example/containers?q=x", list),
        ("//evil.example/containers?q=x", list),
        ("javascript:alert(1)?q=x", list),
    ] {
        assert_eq!(list_address(here, None), shown, "{here}");
    }
    assert_eq!(back_words("/admin/machine?id=a"), words::BULK_BACK);
    assert_eq!(back_words("/machines?tab=updates"), words::BULK_BACK);
    assert_eq!(back_words(list), words::CHANGES_BACK);
}

#[test]
fn the_window_button_is_only_in_the_update_view() {
    let plain = head_actions(true, false, "containers").into_string();
    assert!(!plain.contains(words::UPDATES_IN_WINDOW));
    let updates = head_actions(true, true, "containers").into_string();
    assert!(updates.contains(words::UPDATES_IN_WINDOW));
    assert!(updates.contains("value=\"update-window\""));
    // Ticked containers out of sight are named and asked about first.
    assert!(updates.contains(words::UPDATES_ASK_WINDOW));
}

#[test]
fn the_window_takes_only_what_can_be_updated() {
    use crate::machines::update_window::{self, Window};
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut db).unwrap();
    let (id, _) = crate::machines::add(&db, "media-box", 0).unwrap().unwrap();
    let window = Window {
        days: 1,
        start_minute: 180,
        hours: 2,
    };
    update_window::set(&db, &id, &window).unwrap();
    let mut machine = crate::machines::get(&db, &id).unwrap().unwrap();
    machine.allowed = vec!["update".into()];

    let refused = queue_one(&db, &machine, "db", Some("pinned to one image"), None, 0).unwrap();
    assert!(refused.unwrap_err().contains("pinned to one image"));
    assert!(update_window::waiting(&db, &id).unwrap().is_empty());

    assert!(
        queue_one(&db, &machine, "web", None, None, 0)
            .unwrap()
            .is_ok()
    );
    assert_eq!(update_window::waiting(&db, &id).unwrap().len(), 1);
}
