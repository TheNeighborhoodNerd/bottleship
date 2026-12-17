#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

#[test]
fn a_made_up_tab_is_the_overview() {
    assert_eq!(Tab::from_key("nonsense"), Tab::Overview);
    assert_eq!(Tab::from_key(""), Tab::Overview);
    for tab in Tab::ALL {
        assert_eq!(Tab::from_key(tab.key()), tab);
    }
}

#[test]
fn a_warning_links_to_its_tab() {
    assert_eq!(tab_of("disk"), Tab::Drives);
    assert_eq!(tab_of("drive"), Tab::Drives);
    assert_eq!(tab_of("container"), Tab::Containers);
    assert_eq!(tab_of("unit"), Tab::Services);
    assert_eq!(tab_of("offline"), Tab::Alerts);
}

#[test]
fn the_tab_row_marks_the_current_one_and_counts_what_needs_a_look() {
    let counts = Counts {
        containers: 42,
        services: 0,
        drives_to_watch: 1,
        alerts: 2,
        stacks: false,
    };
    let html = nav("m1", Tab::Drives, &counts).into_string();
    assert!(html.contains("aria-current=\"page\""), "{html}");
    assert!(
        html.contains("Containers 42") && html.contains("Alerts 2"),
        "{html}"
    );
    assert!(html.contains("Drives 1"), "{html}");
    // No count when there is nothing to count.
    assert!(!html.contains("Services 0"), "{html}");
}

#[test]
fn an_odd_machine_id_is_encoded_in_its_links() {
    assert!(tab_address("a b&c", Tab::Usage).contains("a%20b%26c"));
}

#[test]
fn each_empty_tab_says_how_to_fill_it() {
    let allowed = empty(&Missing::NotAllowed("containers")).into_string();
    assert!(
        allowed.contains("GHOSTSHIP_ALLOW") && allowed.contains("containers"),
        "{allowed}"
    );
    let old = empty(&Missing::OldGhostship).into_string();
    assert!(old.contains("Update Ghostship"), "{old}");
}

#[test]
fn a_container_with_no_limit_says_so_and_never_zero() {
    assert!(words::container_memory(210 << 20, None).contains("No limit"));
    assert!(words::container_memory(210 << 20, Some(1 << 30)).contains("1.0 GB"));
}

#[test]
fn the_container_filters_work_without_a_script() {
    let c = |state: &str, health: Option<&str>| ghostship_proto::Container {
        protected: false,
        labels: Vec::new(),
        name: "x".into(),
        image: "i".into(),
        state: state.into(),
        status: String::new(),
        health: health.map(str::to_string),
        ports: Vec::new(),
    };
    assert!(Show::Running.keeps(&c("running", None)));
    assert!(!Show::Running.keeps(&c("running", Some("unhealthy"))));
    assert!(Show::Problems.keeps(&c("running", Some("unhealthy"))));
    assert!(Show::Stopped.keeps(&c("exited", None)));
    assert_eq!(Show::from_key("nonsense"), Show::All);
}

#[test]
fn a_drive_is_sized_the_way_it_is_sold() {
    assert_eq!(words::capacity(8_001_563_222_016), "8 TB");
    assert_eq!(words::capacity(4_000_787_030_016), "4 TB");
    assert_eq!(words::capacity(500_107_862_016), "500.1 GB");
    assert_eq!(words::capacity(1_500_000_000_000), "1.5 TB");
}
