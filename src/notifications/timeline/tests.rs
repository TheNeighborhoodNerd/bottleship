#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;

const M: i64 = 60;

fn entry(id: i64, kind: EventKind, subject: &str, at: i64) -> Entry {
    Entry {
        id,
        title: kind.key().to_string(),
        subject: subject.to_string(),
        message: String::new(),
        at,
        unread: false,
        link: String::new(),
        held: false,
        tone: kind.tone(subject),
        course: Course::Unknown,
        kind: Some(kind),
        thing: None,
        began: None,
    }
}

fn cards(mut entries: Vec<Entry>) -> Vec<Group> {
    match_ends(&mut entries);
    grouped(entries)
}

#[test]
fn a_night_that_took_three_apps_is_one_card() {
    use EventKind::{AppDown, AppUp, MachineCleared, MachineWarning};
    let mut warned = entry(
        1,
        MachineWarning,
        "storage-box: Not heard from (critical)",
        0,
    );
    let mut cleared = entry(5, MachineCleared, "storage-box is answering again", 14 * M);
    warned.thing = Some("host:a/offline/".into());
    cleared.thing.clone_from(&warned.thing);
    let groups = cards(vec![
        warned,
        entry(2, AppDown, "Jellyfin", M),
        entry(3, AppDown, "Immich", M),
        entry(4, AppDown, "Audiobookshelf", 2 * M),
        cleared,
        entry(6, AppUp, "Jellyfin", 15 * M),
        entry(7, AppUp, "Immich", 15 * M),
        entry(8, AppUp, "Audiobookshelf", 16 * M),
    ]);
    assert_eq!(groups.len(), 1);
    let night = &groups[0];
    assert_eq!(
        night.heading(),
        "storage-box first, then Jellyfin, Immich, Audiobookshelf"
    );
    assert_eq!(night.summary(), "8 alerts in 16 min. All back to normal.");
    assert_eq!(night.tone(), Tone::Good);
    assert_eq!(night.entries[0].course, Course::Lasted(14 * M));
    assert_eq!(night.entries[7].course, Course::After(14 * M));
    assert_eq!(night.ids(), "1,2,3,4,5,6,7,8");
}

#[test]
fn one_still_wrong_keeps_the_card_a_problem() {
    use EventKind::{AppDown, AppUp};
    let groups = cards(vec![
        entry(1, AppDown, "Jellyfin", 0),
        entry(2, AppDown, "Immich", 0),
        entry(3, AppUp, "Jellyfin", 5 * M),
    ]);
    assert_eq!(groups.len(), 1);
    assert!(!groups[0].all_over());
    assert_eq!(groups[0].tone(), Tone::Problem);
    assert_eq!(groups[0].summary(), "3 alerts in 5 min.");
    // Both in the same second: neither is said to be first.
    assert_eq!(groups[0].heading(), "Jellyfin, Immich");
}

#[test]
fn a_card_with_something_else_to_look_at_is_not_back_to_normal() {
    use EventKind::{AppDown, AppUp, DiskFullSoon, MemberJoined};
    let with = |other: EventKind| {
        cards(vec![
            entry(1, AppDown, "Jellyfin", 0),
            entry(2, other, "", M),
            entry(3, AppUp, "Jellyfin", 5 * M),
        ])
        .remove(0)
    };
    let look = with(DiskFullSoon);
    assert_eq!(look.summary(), "3 alerts in 5 min.");
    assert_ne!(look.tone(), Tone::Good);
    assert!(with(MemberJoined).all_over(), "that is only good to know");
}

#[test]
fn a_host_that_got_worse_gives_no_wrong_length() {
    use EventKind::{MachineCleared, MachineWarning};
    let mut entries = vec![
        entry(1, MachineWarning, "attic: Disk (warning)", 0),
        entry(2, MachineWarning, "attic: Disk (critical)", 2 * 24 * 60 * M),
        entry(3, MachineCleared, "attic: Disk", 2 * 24 * 60 * M + 60 * M),
    ];
    for one in &mut entries {
        one.thing = Some("host:a/disk//".into());
    }
    match_ends(&mut entries);
    let courses: Vec<Course> = entries.iter().map(|entry| entry.course).collect();
    assert_eq!(courses, [Course::Over, Course::Over, Course::Unknown]);
}

#[test]
fn an_end_joins_its_problem_within_two_hours_and_stands_alone_after() {
    use EventKind::{AppDown, AppUp, MemberJoined};
    let soon = cards(vec![
        entry(1, AppDown, "Vaultwarden", 0),
        entry(2, MemberJoined, "robin", 30 * M),
        entry(3, AppUp, "Vaultwarden", 100 * M),
    ]);
    assert_eq!(
        soon.iter().map(Group::ids).collect::<Vec<_>>(),
        ["1,3", "2"]
    );
    let late = cards(vec![
        entry(1, AppDown, "Vaultwarden", 0),
        entry(2, AppUp, "Vaultwarden", 9 * 60 * M),
    ]);
    assert_eq!(late.len(), 2);
    assert_eq!(late[1].entries[0].course, Course::After(9 * 60 * M));
}

#[test]
fn a_stream_of_alerts_is_cut_into_cards_of_two_hours() {
    let many = (0..30)
        .map(|n| entry(n, EventKind::DeviceNew, &n.to_string(), n * 10 * M))
        .collect();
    let groups = cards(many);
    assert_eq!(groups.len(), 3);
    for group in &groups {
        let last = group.entries.last().unwrap().at;
        assert!(last - group.at() <= LONGEST_SECONDS);
        assert_eq!(group.heading(), "device_new", "what they share");
    }
}

#[test]
fn only_the_same_thing_and_the_right_kind_are_matched() {
    use EventKind::{AppDown, AppStillDown, AppUp, HeartbeatBack, HeartbeatLate, SuricataStopped};
    let mut entries = vec![
        entry(1, SuricataStopped, "media", 0),
        entry(2, HeartbeatLate, "media", 1),
        entry(3, HeartbeatBack, "media", 100),
        // Its end was never told, so the length goes from the second one.
        entry(4, AppDown, "Immich", 0),
        entry(5, AppDown, "Immich", 1000),
        entry(6, AppStillDown, "Immich", 1300),
        entry(7, AppUp, "Immich", 1600),
        entry(8, AppUp, "Kavita", 1700),
    ];
    match_ends(&mut entries);
    let courses: Vec<Course> = entries.iter().map(|entry| entry.course).collect();
    assert_eq!(
        courses,
        [
            Course::Unknown,
            Course::Lasted(99),
            Course::After(99),
            Course::Over,
            Course::Lasted(600),
            Course::Over,
            Course::After(600),
            Course::Unknown,
        ]
    );
}

#[test]
fn a_body_gives_its_message_and_subject_apart() {
    assert_eq!(
        split("It stopped.\n\nAbout: Immich"),
        ("It stopped.".into(), "Immich".into())
    );
    assert_eq!(
        split("Someone joined.\n\nAbout: robin\nInvited by sam."),
        ("Someone joined.\nInvited by sam.".into(), "robin".into())
    );
    assert_eq!(split("Plain."), ("Plain.".into(), String::new()));
}

#[test]
fn a_message_that_is_all_there_is_needs_no_folding() {
    let mut one = entry(1, EventKind::DeviceNew, "", 0);
    one.message = "attic restarted at 03:12.".into();
    assert_eq!(one.plain(), Some("attic restarted at 03:12."));
    one.message = "x".repeat(PLAIN_CHARS + 1);
    assert_eq!((one.plain(), one.short()), (None, None));
    one.subject = "attic".into();
    assert_eq!((one.plain(), one.short()), (None, Some("attic")));
}

#[test]
fn one_problem_names_its_card() {
    use EventKind::{AppDown, AppUp, MemberJoined, UpdatePutBack};
    let night = |other: Entry| {
        cards(vec![
            entry(1, AppDown, "Vaultwarden", 0),
            other,
            entry(3, AppUp, "Vaultwarden", 9 * M),
        ])[0]
            .heading()
    };
    let about_it = entry(2, UpdatePutBack, "vaultwarden on attic", M);
    assert_eq!(night(about_it), "Vaultwarden");
    let not = entry(2, MemberJoined, "robin", M);
    assert_eq!(night(not), "Vaultwarden, and 1 more");
}

#[test]
fn a_long_heading_is_cut() {
    let down = (0..9)
        .map(|n| {
            let name = [&n.to_string(), "-", &"x".repeat(60)].concat();
            entry(n, EventKind::AppDown, &name, n)
        })
        .collect();
    let heading = cards(down)[0].heading();
    assert!(heading.ends_with(", 4 more"), "{heading}");
    assert!(heading.chars().count() < 260, "{heading}");
}

#[test]
fn every_kind_that_ends_another_is_good_news() {
    for kind in EventKind::ALL {
        if !kind.ends().is_empty() {
            assert_eq!(kind.tone(""), Tone::Good, "{}", kind.key());
            assert!(!kind.can_end(), "{}", kind.key());
        }
    }
}

#[test]
fn lengths_are_short() {
    for (seconds, said) in [
        (59, "under a minute"),
        (14 * M, "14 min"),
        (120 * M, "2 h"),
        (163 * M, "2 h 43 min"),
        (72 * 60 * M, "3 days"),
    ] {
        assert_eq!(words::length(seconds), said);
    }
}
