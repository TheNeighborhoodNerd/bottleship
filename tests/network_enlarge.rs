//! The Network maps no longer zoom with the mouse wheel (the wheel scrolls
//! the page), and a click on a device enlarges it (plan 2026-12-17,
//! network-map-click-to-enlarge). The scripts run in a browser, so what is
//! pinned here is what they contain; the behaviour is checked in a browser.

const TOPOLOGY: &str = include_str!("../static/network-graph.js");
const DIAGRAM: &str = include_str!("../static/network-diagram.js");
const STYLES: &str = include_str!("../static/bottleship.css");

#[test]
fn neither_map_listens_to_the_wheel() {
    assert!(!TOPOLOGY.contains("addEventListener(\"wheel\""));
    assert!(!DIAGRAM.contains("addEventListener(\"wheel\""));
}

#[test]
fn drag_pinch_buttons_and_keys_stay() {
    for kept in ["pointermove", "data-zoom", "\"+\"", "fit(true)"] {
        assert!(TOPOLOGY.contains(kept), "topology lost {kept}");
    }
    for kept in ["pointermove", "pinch"] {
        assert!(DIAGRAM.contains(kept), "diagram lost {kept}");
    }
}

#[test]
fn the_choice_lives_outside_draw_and_escape_puts_it_back() {
    assert!(TOPOLOGY.contains("var selectedId = null;"));
    assert!(TOPOLOGY.contains("e.key !== \"Escape\""));
    // A plain click picks; a modified click still goes to the device page.
    assert!(TOPOLOGY.contains("e.ctrlKey || e.metaKey"));
    assert!(TOPOLOGY.contains("aria-expanded"));
}

#[test]
fn the_card_words_come_from_the_page_not_the_script() {
    for attribute in [
        "data-via",
        "data-open-details",
        "data-esc-hint",
        "data-kinds",
        "data-card",
    ] {
        assert!(
            TOPOLOGY.contains(attribute),
            "script does not read {attribute}"
        );
    }
}

#[test]
fn card_and_motion_rules_are_styled() {
    for rule in [".net-sel", ".net-tall", ".net-tall-new", ".net-picked"] {
        assert!(STYLES.contains(rule), "no style for {rule}");
    }
    assert!(STYLES.contains("prefers-reduced-motion"));
    assert!(STYLES.contains("forced-colors"));
}

#[test]
fn the_panels_follow_the_pages_width_not_the_windows() {
    // A theme with art beside the content (Glitter's) leaves a narrow page in a
    // wide window: the Hardware Map's panel waits for the page's own width,
    // and the map's options start hidden on a narrow page.
    assert!(STYLES.contains("container: net-main / inline-size"));
    assert!(STYLES.contains("@container net-main (min-width: 58rem)"));
    assert!(TOPOLOGY.contains("root.clientWidth < 928"));
    // The Clients table drops its least needed columns there instead of scrolling.
    assert!(STYLES.contains(".net-clients col:is(.net-col-kind, .net-col-signal, .net-col-rates)"));
}

/// Picking a device dims the other links, never the moving traffic.
#[test]
fn the_open_card_does_not_dim_the_traffic_flow() {
    assert!(STYLES.contains(".net-picked path[data-to]:not(.net-px, .net-glow, .net-band)"));
    assert!(!STYLES.contains(".net-picked path[data-to] { filter: opacity"));
    assert!(!STYLES.contains(".net-picked .net-px"));
}

const PAGE: &str = include_str!("../src/web/pages/network_map.rs");

/// X (2026-12-18): the traffic flow is the point of the map and must show
/// every time. It is on by default, a saved "off" from before the switch
/// could be reached from the map is not read, and while it is off the map
/// says so and turns it on in one click.
#[test]
fn the_traffic_flow_is_on_by_default_and_an_off_state_is_visible() {
    assert!(TOPOLOGY.contains("remembered(\"net-traffic-v2\", true)"));
    assert!(TOPOLOGY.contains("remembered(\"net-motion-v2\", true)"));
    // The old keys are no longer read.
    assert!(!TOPOLOGY.contains("remembered(\"net-traffic\""));
    assert!(!TOPOLOGY.contains("remembered(\"net-motion\""));
    // The chip on the map and the button in its toolbar, both wired.
    for wired in [
        "data-net-flow-chip",
        "data-net-flow-toggle",
        "data-net-flow-on",
    ] {
        assert!(TOPOLOGY.contains(wired), "script lost {wired}");
        assert!(PAGE.contains(wired), "page lost {wired}");
    }
    // The toolbar button uses the sprite like the rest of the app, not a text glyph.
    assert!(PAGE.contains("icon(\"activity\")"));
    assert!(TOPOLOGY.contains("flowChip.hidden = traffic.checked"));
    assert!(STYLES.contains(".net-flow-chip[hidden] { display: none; }"));
}

/// The flow can be drawn three ways (#627); the river unless another is chosen.
#[test]
fn the_flow_has_three_styles_and_the_river_is_the_default() {
    let flow = include_str!("../static/network-flow.js");
    for style in ["lanes", "comets", "river"] {
        assert!(
            PAGE.contains(&format!("data-net-flow-style=\"{style}\"")),
            "page lost the {style} choice"
        );
    }
    assert!(flow.contains("style = \"river\""));
    // A choice kept in this browser still wins.
    assert!(flow.contains("if (STYLES.indexOf(saved) >= 0) style = saved;"));
    assert!(PAGE.contains("data-net-flow-style=\"river\" aria-pressed=\"true\""));
}

/// Less motion stops the dashes moving; the lanes, glow, bands and rates stay.
#[test]
fn less_motion_stops_the_flow_moving_but_never_hides_it() {
    assert!(
        STYLES.contains("@media (prefers-reduced-motion: reduce) { .net-px { animation: none; } }")
    );
    assert!(STYLES.contains(".net-still .net-px { animation: none; }"));
    for lane in [".net-px", ".net-glow", ".net-band", ".net-lane"] {
        assert!(
            !STYLES.contains(&format!("{lane} {{ display: none")),
            "{lane} must not be hidden"
        );
    }
}
