#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;

#[test]
fn picks_are_checked_and_capped() {
    assert_eq!(parse_picks(&[]), Err(BulkRefused::None));
    let many: Vec<String> = (0..=MAX_PICKS).map(|n| format!("machine-1/c{n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(parse_picks(&many), Err(BulkRefused::TooMany));
    let exactly: Vec<&str> = many[..MAX_PICKS].to_vec();
    assert_eq!(parse_picks(&exactly).map(|p| p.len()), Ok(MAX_PICKS));
    // Bad names are dropped; with nothing left, none.
    assert_eq!(
        parse_picks(&["bad/../x", "../etc/passwd", "noslash"]),
        Err(BulkRefused::None)
    );
    let picks = parse_picks(&["machine-1/web", "machine-1/web", "machine-2/db"]).unwrap();
    assert_eq!(
        picks,
        vec![
            ("machine-1".to_string(), "web".to_string()),
            ("machine-2".to_string(), "db".to_string())
        ]
    );
}

#[test]
fn a_forgotten_run_says_so() {
    assert_eq!(get("no-such-run", 1_000), None);
}

#[test]
fn a_run_is_finished_when_every_item_is() {
    let mut run = Run {
        token: "t".into(),
        job: Job::Act(ContainerAction::Restart),
        told: Vec::new(),
        back: None,
        items: vec![
            ("m".into(), "web".into(), ItemState::Done("ok".into())),
            ("m".into(), "db".into(), ItemState::Working),
        ],
        names: HashMap::new(),
        started: 0,
    };
    assert!(!run.finished());
    run.items[1].2 = ItemState::NoAnswer;
    assert!(run.finished());
}

#[test]
fn a_known_refusal_is_said_in_bottleships_own_words() {
    let raw = "can't reach systemd: org.freedesktop.DBus.Error.AccessDenied: An AppArmor policy prevents this sender";
    assert_eq!(brief(raw), crate::machines::words::APPARMOR_BUS);
}

#[test]
fn a_kept_run_holds_no_write() {
    let place = ghostship_proto::stacks::StackPlace {
        kind: ghostship_proto::stacks::StackKind::Quadlet,
        role: ghostship_proto::stacks::FolderRole::Stacks,
        folder: 0,
        name: "media".into(),
    };
    let job = Job::Deploy(Box::new(Deploy {
        place: place.clone(),
        shown: "media".into(),
        word: "deploy",
        expect: Vec::new(),
        by: None,
        save: Some(Box::new(Save {
            request: crate::machines::asks::StackWrite {
                place,
                files: Vec::new(),
                remove: Vec::new(),
                expect: Vec::new(),
                deploy: true,
                put_back_on_failure: false,
            },
            stop_first: Vec::new(),
            source: crate::stacks::store::Source::Hand,
            template: None,
            names: Vec::new(),
        })),
    }));
    assert!(matches!(job.kept(), Job::Deploy(kept) if kept.save.is_none()));
}

#[test]
fn one_ticked_container_is_not_taken_for_its_own_button() {
    assert!(to_one_container("/containers/one?id=a&name=web"));
    assert!(to_one_container("/admin/machine?id=a"));
    assert!(!to_one_container("/containers?part=containers&host=a"));
    assert!(!to_one_container("/containers/changes?list=%2Fcontainers"));
    assert!(!to_one_container("/machines?tab=updates"));
}
