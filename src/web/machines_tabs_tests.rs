#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

#[test]
fn a_made_up_tab_is_the_overview() {
    assert_eq!(Tab::from_key("nonsense"), Tab::Overview);
    assert_eq!(Tab::from_key(""), Tab::Overview);
    for tab in Tab::ALL {
        assert_eq!(Tab::from_key(tab.key()), tab);
    }
    // Old addresses still land: Network is Traffic, Alerts is the Overview,
    // and the Containers tab still draws for the pages that link back to it.
    assert_eq!(Tab::from_key("network"), Tab::Traffic);
    assert_eq!(Tab::from_key("alerts"), Tab::Overview);
    assert_eq!(Tab::from_key("containers"), Tab::Containers);
    assert_eq!(Tab::from_key("usage"), Tab::Usage);
    assert!(Tab::ALL.contains(&Tab::Containers) && !Tab::ALL.contains(&Tab::Usage));
}

#[test]
fn a_warning_links_to_where_it_is_looked_into() {
    assert!(alert_address("m1", "disk").ends_with("tab=drives"));
    assert!(alert_address("m1", "drive").ends_with("tab=drives"));
    assert_eq!(alert_address("m1", "container"), "/containers?host=m1");
    assert!(alert_address("m1", "unit").ends_with("tab=services"));
    assert!(alert_address("m1", "check").ends_with("tab=traffic"));
    assert!(alert_address("m1", "offline").ends_with("tab=overview#alerts"));
    assert_eq!(alert_place("container"), words::TAB_CONTAINERS);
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
    // The first tab is Core; it counts this host's alerts.
    assert!(
        html.contains("Core <span class=\"tab-count\">2</span>"),
        "{html}"
    );
    assert!(
        html.contains("Drives <span class=\"tab-count\">1</span>"),
        "{html}"
    );
    assert!(
        html.contains("tab=traffic") && html.contains("Traffic"),
        "{html}"
    );
    assert!(
        !html.contains("tab=alerts") && !html.contains("tab=network"),
        "{html}"
    );
    // No count when there is nothing to count.
    assert!(!html.contains(">0<"), "{html}");
    // Containers is this host's own list, under its tab.
    assert!(
        html.contains("Containers <span class=\"tab-count\">42</span>"),
        "{html}"
    );
    assert!(html.contains("tab=containers"), "{html}");
    assert!(!html.contains("part=stacks"), "no stacks, no link: {html}");
    let with_stacks = nav(
        "m1",
        Tab::Overview,
        &Counts {
            stacks: true,
            ..counts
        },
    )
    .into_string();
    assert!(
        with_stacks.contains("href=\"/containers?part=stacks&amp;host=m1\""),
        "{with_stacks}"
    );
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
fn a_drive_is_sized_the_way_it_is_sold() {
    assert_eq!(words::capacity(8_001_563_222_016), "8 TB");
    assert_eq!(words::capacity(4_000_787_030_016), "4 TB");
    assert_eq!(words::capacity(500_107_862_016), "500.1 GB");
    assert_eq!(words::capacity(1_500_000_000_000), "1.5 TB");
}
