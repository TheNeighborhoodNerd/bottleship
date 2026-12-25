#![allow(clippy::unwrap_used, clippy::panic)]

use super::{ShownLine, WidgetView, local_view};
use crate::dashboards::{
    AlertRow, ContainerRow, Local, MachineHealth, MachineReading, MachineWarning,
};
use crate::dashboards::{Tile, TileKind};
use crate::web::ui::Ui;

fn tile_with(kind: TileKind, local: Local) -> Tile {
    Tile {
        id: crate::dashboards::TileId::new(1),
        kind,
        title: "Item".to_string(),
        address: String::new(),
        home_address: String::new(),
        address_here: String::new(),
        body: String::new(),
        width: 2,
        height: 2,
        access: crate::dashboards::TileAccess::Same,
        up: None,
        widget: None,
        icon: None,
        machine_id: None,
        machine: None,
        options: serde_json::Map::new(),
        bookmarks: Vec::new(),
        reads: Vec::new(),
        local: Some(local),
    }
}

fn lines(view: WidgetView) -> Vec<ShownLine> {
    match view {
        WidgetView::Lines(lines) | WidgetView::Table(lines) | WidgetView::Rich(lines) => lines,
        _ => panic!("expected lines"),
    }
}

fn machine(name: &str, last_seen: i64, with_reading: bool) -> MachineHealth {
    MachineHealth {
        day: Vec::new(),
        name: name.to_string(),
        paired: true,
        last_seen: Some(last_seen),
        reading: with_reading.then(|| MachineReading {
            at: last_seen,
            cpu: 37,
            memory_used: 6 << 30,
            memory_total: 16 << 30,
            disks: vec![("system".to_string(), 90 << 30, 100 << 30)],
            temperatures: vec![("cpu".to_string(), 61)],
        }),
        warnings: vec![MachineWarning {
            critical: true,
            detail: "Disk system is 90 % full".to_string(),
        }],
    }
}

#[test]
fn a_machines_item_shows_each_paired_machine_and_says_when_one_is_quiet() {
    let ui = Ui::current();
    let now = 1_800_000_000;
    let local = Local::Machines(vec![
        machine("Basement", now - 5, true),
        machine("Attic", now - 86_400, true),
    ]);
    let tile = tile_with(TileKind::Machines, local);
    let shown = lines(local_view(&ui, &tile, now));
    assert_eq!(shown.len(), 2);
    let text: String = shown
        .iter()
        .map(|line| format!("{} | {} ;", line.main, line.sub))
        .collect();
    assert!(text.contains("Basement"), "{text}");
    assert!(text.contains("37"), "{text}");
    // The quiet one gives no stale numbers.
    let attic = shown
        .iter()
        .find(|line| line.main.contains("Attic"))
        .unwrap();
    assert!(!attic.sub.contains("37"), "{}", attic.sub);
}

#[test]
fn a_containers_item_puts_trouble_first_and_can_show_only_running() {
    let ui = Ui::current();
    let row = |name: &str, state: &str, health: Option<&str>| ContainerRow {
        machine: "Basement".to_string(),
        name: name.to_string(),
        image: "x/y".to_string(),
        state: state.to_string(),
        health: health.map(ToString::to_string),
        cpu_tenths: Some(123),
        memory_used: Some(512 << 20),
        problem: None,
    };
    let local = Local::Containers(vec![
        row("alpha", "running", Some("healthy")),
        row("zeta", "exited", None),
        row("mid", "running", Some("unhealthy")),
    ]);
    let mut tile = tile_with(TileKind::Containers, local);
    let all = lines(local_view(&ui, &tile, 0));
    let order: Vec<&str> = all.iter().map(|line| line.main.as_str()).collect();
    assert_eq!(order, ["mid", "zeta", "alpha"]);
    assert!(all[2].sub.contains("12.3%"), "{}", all[2].sub);
    tile.options.insert(
        crate::dashboards::words::OPTION_RUNNING_ONLY.to_string(),
        serde_json::Value::Bool(true),
    );
    let running = lines(local_view(&ui, &tile, 0));
    assert_eq!(running.len(), 2);
}

#[test]
fn an_alerts_item_lists_what_is_wrong_and_says_so_when_nothing_is() {
    let ui = Ui::current();
    let now = crate::web::now();
    let local = Local::Alerts(vec![
        AlertRow {
            source: "Basement".to_string(),
            detail: "Disk system is 90 % full".to_string(),
            critical: true,
            since: now - 3600,
        },
        AlertRow {
            source: "Shop".to_string(),
            detail: String::new(),
            critical: true,
            since: now - 60,
        },
    ]);
    let shown = lines(local_view(&ui, &tile_with(TileKind::Alerts, local), now));
    assert_eq!(shown.len(), 2);
    assert!(shown[0].sub.contains("Disk system"), "{}", shown[0].sub);
    // A check that is down has no detail of its own: the item says it is down.
    assert!(!shown[1].sub.is_empty());
    let none = local_view(
        &ui,
        &tile_with(TileKind::Alerts, Local::Alerts(Vec::new())),
        now,
    );
    assert!(matches!(none, WidgetView::Note(_)));
}

/// Set to the person's own alerts, the item has the bell's boxes, one
/// delete form and a Refresh anyone can use, and a sound only when chosen.
#[test]
fn an_alerts_item_can_show_the_persons_own_alerts() {
    use super::{Showing, tile_face};
    let row = crate::notifications::Notification {
        id: 7,
        kind: "backup_failed".to_string(),
        title: "Backup <b>failed</b>".to_string(),
        body: "About: nightly".to_string(),
        created_at: 100,
        unread: true,
        link: String::new(),
        held: false,
    };
    let showing = Showing {
        admin: false,
        editing: false,
        frames_on: false,
        acts: false,
    };
    let mut tile = tile_with(TileKind::Alerts, Local::OwnAlerts(vec![row]));
    tile.options.insert(
        crate::dashboards::words::OPTION_ALERTS_SHOW.to_string(),
        crate::dashboards::words::ALERTS_SHOW_OWN.into(),
    );
    let drawn = tile_face(&Ui::current(), &tile, 1, showing).into_string();
    assert!(drawn.contains("data-ids=\"7\""), "{drawn}");
    assert!(drawn.contains("Backup &lt;b&gt;failed"), "{drawn}");
    assert!(drawn.contains("data-refresh-board"), "{drawn}");
    assert_eq!(drawn.matches("<form").count(), 1, "{drawn}");
    assert!(!drawn.contains("data-sound"), "{drawn}");
    tile.options.insert(
        crate::dashboards::words::OPTION_ALERTS_SOUND.to_string(),
        true.into(),
    );
    let drawn = tile_face(&Ui::current(), &tile, 1, showing).into_string();
    assert!(drawn.contains("data-sound"), "{drawn}");
    // Nobody signed in: nothing of anyone's.
    tile.local = None;
    let drawn = tile_face(&Ui::current(), &tile, 1, showing).into_string();
    assert!(!drawn.contains("bell-tick"), "{drawn}");
}

fn face_of(kind: TileKind, title: &str, body: &str, options: serde_json::Value) -> String {
    use super::{Showing, tile_face};
    let mut tile = tile_with(kind, Local::Alerts(Vec::new()));
    tile.local = None;
    tile.title = title.to_string();
    tile.address = "http://jellyfin.lan".to_string();
    tile.body = body.to_string();
    if let serde_json::Value::Object(map) = options {
        tile.options = map;
    }
    let showing = Showing {
        admin: true,
        editing: false,
        frames_on: false,
        acts: false,
    };
    tile_face(&Ui::current(), &tile, 1, showing).into_string()
}

/// #528: a description is shown under the name, as words (never as HTML),
/// only its first line, and not at all when the item says hidden.
#[test]
fn an_apps_description_is_drawn_under_its_name() {
    let shown = face_of(
        TileKind::App,
        "Jellyfin",
        "Films and <b>shows</b>",
        serde_json::json!({}),
    );
    assert!(shown.contains("tile-description"), "{shown}");
    assert!(
        shown.contains("Films and &lt;b&gt;shows&lt;/b&gt;"),
        "{shown}"
    );
    assert!(!shown.contains("<b>"), "{shown}");
    let hidden = face_of(
        TileKind::App,
        "Jellyfin",
        "Films",
        serde_json::json!({"descriptionDisplayMode": "hidden"}),
    );
    assert!(!hidden.contains("tile-description"), "{hidden}");
    // As a tooltip it is in the link's title, not under the name.
    let tooltip = face_of(
        TileKind::App,
        "Jellyfin",
        "Films",
        serde_json::json!({"descriptionDisplayMode": "tooltip"}),
    );
    assert!(!tooltip.contains("tile-description"), "{tooltip}");
    assert!(tooltip.contains("title=\"Jellyfin: Films\""), "{tooltip}");
    // A link keeps its own, in its options.
    let link = face_of(
        TileKind::Link,
        "Wiki",
        "",
        serde_json::json!({"description": "Family notes"}),
    );
    assert!(link.contains("Family notes"), "{link}");
    // None at all draws nothing extra.
    let none = face_of(TileKind::App, "Jellyfin", "", serde_json::json!({}));
    assert!(!none.contains("tile-description"), "{none}");
}

/// #527: a heading is its words and nothing else.
#[test]
fn a_heading_draws_only_its_words() {
    let shown = face_of(TileKind::Heading, "Media", "", serde_json::json!({}));
    assert!(
        shown.contains("tile-heading") && shown.contains("Media"),
        "{shown}"
    );
    assert!(!shown.contains("<a "), "{shown}");
}

/// Homarr's refresh button: an admin sees it on a connected item, and
/// nobody else does.
#[test]
fn a_connected_item_offers_refresh_to_an_admin_only() {
    use super::{Showing, tile_face};
    let tile = tile_with(TileKind::Downloads, Local::Alerts(Vec::new()));
    let draw = |admin: bool| {
        let showing = Showing {
            admin,
            editing: false,
            frames_on: false,
            acts: false,
        };
        tile_face(&Ui::current(), &tile, 1, showing).into_string()
    };
    assert!(draw(true).contains("tile-refresh"));
    assert!(!draw(false).contains("tile-refresh"));
}

/// A line may lead to its own page on the app; the link is drawn when the
/// line has one, and only an admin gets it (it is the app's home address).
#[test]
fn a_lines_link_is_drawn_for_admins_only() {
    let line = crate::widgets::Line::new("Alien", "", None)
        .with_link(Some("http://radarr.lan:7878/movie/alien-1979".to_string()));
    assert!(
        line.link.is_none(),
        "a link is a path until the address is put before it"
    );
    let line = crate::widgets::Line::new("Alien", "", None)
        .with_link(Some("/movie/alien-1979".to_string()));
    assert_eq!(line.link.as_deref(), Some("/movie/alien-1979"));
    assert!(line.clone().for_everyone().link.is_none());
    // A path that could climb out is refused.
    assert!(
        crate::widgets::Line::new("x", "", None)
            .with_link(Some("/a/../b".to_string()))
            .link
            .is_none()
    );
}
