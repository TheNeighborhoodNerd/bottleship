//! "My diagram" (Homelable's idea, built into the Network page): the
//! admin arranges devices on a canvas, chooses how each is drawn, and sees
//! each one's state live. It uses the one device list; nothing is scanned
//! here. Positions are whole numbers in a 1000 by 600 box.

use rusqlite::Connection;

use crate::integrations::devices::Kind;

pub const WIDTH: i64 = 1000;
pub const HEIGHT: i64 = 600;

/// How a device is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Box,
    Round,
    Pill,
    /// Only its name and state, for crowded diagrams.
    Small,
}

impl Style {
    pub const ALL: [Style; 4] = [Style::Box, Style::Round, Style::Pill, Style::Small];

    pub fn key(self) -> &'static str {
        match self {
            Style::Box => "box",
            Style::Round => "round",
            Style::Pill => "pill",
            Style::Small => "small",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.key() == text)
    }
}

/// What sort of thing a device is, for the icon and colour on its node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeType {
    Router,
    Switch,
    AccessPoint,
    Server,
    Computer,
    Phone,
    Storage,
    Tv,
    Printer,
    Other,
}

impl NodeType {
    pub const ALL: [NodeType; 10] = [
        NodeType::Router,
        NodeType::Switch,
        NodeType::AccessPoint,
        NodeType::Server,
        NodeType::Computer,
        NodeType::Phone,
        NodeType::Storage,
        NodeType::Tv,
        NodeType::Printer,
        NodeType::Other,
    ];

    pub fn key(self) -> &'static str {
        match self {
            NodeType::Router => "router",
            NodeType::Switch => "switch",
            NodeType::AccessPoint => "access_point",
            NodeType::Server => "server",
            NodeType::Computer => "computer",
            NodeType::Phone => "phone",
            NodeType::Storage => "storage",
            NodeType::Tv => "tv",
            NodeType::Printer => "printer",
            NodeType::Other => "other",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == text)
    }

    /// The id of its symbol in the icon sprite.
    pub fn icon(self) -> &'static str {
        match self {
            NodeType::Router => "router",
            NodeType::Switch => "network",
            NodeType::AccessPoint => "wifi",
            NodeType::Server => "server",
            NodeType::Computer => "monitor",
            NodeType::Phone => "smartphone",
            NodeType::Storage => "hard-drive",
            NodeType::Tv => "tv",
            NodeType::Printer => "printer",
            NodeType::Other => "box",
        }
    }

    /// The theme colour it is drawn in (a name from the theme's palette).
    /// The type is also told by its icon and in words, so colour is never alone.
    pub fn colour_token(self) -> &'static str {
        match self {
            NodeType::Router | NodeType::Storage => "link",
            NodeType::Switch => "focus",
            NodeType::AccessPoint => "important",
            NodeType::Server => "done",
            NodeType::Computer | NodeType::Printer => "text",
            NodeType::Phone | NodeType::Tv => "button",
            NodeType::Other => "muted",
        }
    }

    /// The classes of a node's group: the node, and its type's colour.
    pub fn node_class(self) -> &'static str {
        match self {
            NodeType::Router => "diagram-node diagram-type-router",
            NodeType::Switch => "diagram-node diagram-type-switch",
            NodeType::AccessPoint => "diagram-node diagram-type-access_point",
            NodeType::Server => "diagram-node diagram-type-server",
            NodeType::Computer => "diagram-node diagram-type-computer",
            NodeType::Phone => "diagram-node diagram-type-phone",
            NodeType::Storage => "diagram-node diagram-type-storage",
            NodeType::Tv => "diagram-node diagram-type-tv",
            NodeType::Printer => "diagram-node diagram-type-printer",
            NodeType::Other => "diagram-node diagram-type-other",
        }
    }

    /// The class its colour comes from (the stylesheet, never a style).
    pub fn class(self) -> &'static str {
        match self {
            NodeType::Router => "diagram-type-router",
            NodeType::Switch => "diagram-type-switch",
            NodeType::AccessPoint => "diagram-type-access_point",
            NodeType::Server => "diagram-type-server",
            NodeType::Computer => "diagram-type-computer",
            NodeType::Phone => "diagram-type-phone",
            NodeType::Storage => "diagram-type-storage",
            NodeType::Tv => "diagram-type-tv",
            NodeType::Printer => "diagram-type-printer",
            NodeType::Other => "diagram-type-other",
        }
    }
}

/// The first line of the downloaded picture.
pub const XML_HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
/// How the download is offered: as a file, not a page.
pub const DOWNLOAD_DISPOSITION: &str = "attachment; filename=\"diagram.svg\"";

/// The download's one stylesheet, with every theme colour already worked out
/// (a file opened elsewhere has no theme to ask).
pub fn export_css(palette: &crate::theme::manifest::Palette) -> String {
    let entries = palette.entries();
    let colour = |name: &str| {
        entries
            .iter()
            .find(|(key, _)| *key == name)
            .map_or("#000000", |(_, value)| *value)
    };
    let mut css = format!(
        ".diagram-bg{{fill:{background}}}\
         .diagram-shape{{fill:{surface};stroke:{link};stroke-width:2}}\
         .diagram-icon{{fill:none;stroke:{link};stroke-width:2;stroke-linecap:round;stroke-linejoin:round}}\
         .diagram-name{{fill:{text};font-weight:600;font-family:sans-serif}}\
         .diagram-state{{fill:{muted};font-family:sans-serif}}\
         .diagram-address{{fill:{muted};font-family:ui-monospace,Menlo,Consolas,monospace}}\
         .diagram-link{{stroke:{muted};stroke-width:2;fill:none}}\
         .diagram-wifi{{stroke-dasharray:6 5}}\
         .diagram-own{{stroke:{link};stroke-width:2;stroke-linecap:round;stroke-dasharray:1 6;fill:none}}\
         .diagram-link-label rect{{fill:{background};stroke:{border}}}\
         .diagram-link-label text{{fill:{text};font-family:sans-serif}}",
        background = colour("background"),
        surface = colour("surface"),
        link = colour("link"),
        text = colour("text"),
        muted = colour("muted"),
        border = colour("border"),
    );
    for kind in NodeType::ALL {
        css.push_str(&format!(
            ".{class} .diagram-shape,.{class} .diagram-icon{{stroke:{value}}}",
            class = kind.class(),
            value = colour(kind.colour_token()),
        ));
    }
    css.push_str(&format!(
        ".diagram-node .diagram-shape.diagram-off{{stroke:{};stroke-dasharray:5 4}}",
        colour("muted")
    ));
    css
}

/// The type to draw: the admin's choice, else what the network says (only
/// routers, switches and access points are told apart there), else what
/// the device says it is over multicast DNS (`announced` kinds words).
pub fn node_type(chosen: Option<NodeType>, seen: Option<Kind>, announced: &[String]) -> NodeType {
    chosen.unwrap_or(match seen {
        Some(Kind::Router) => NodeType::Router,
        Some(Kind::Switch) => NodeType::Switch,
        Some(Kind::AccessPoint) => NodeType::AccessPoint,
        _ => announced_type(announced),
    })
}

/// What a device's multicast DNS kinds suggest, first match in this order.
fn announced_type(announced: &[String]) -> NodeType {
    let says = |words: &[&str]| announced.iter().any(|word| words.contains(&word.as_str()));
    if says(&["printer", "scanner"]) {
        NodeType::Printer
    } else if says(&["cast", "airplay"]) {
        NodeType::Tv
    } else if says(&["files"]) {
        NodeType::Storage
    } else if says(&["computer", "screen_sharing"]) {
        NodeType::Computer
    } else {
        NodeType::Other
    }
}

/// The address shown on a node: the first IPv4 one, else the first.
pub fn address_line(ips: &[String]) -> Option<&str> {
    ips.iter()
        .find(|ip| ip.parse::<std::net::Ipv4Addr>().is_ok())
        .or_else(|| ips.first())
        .map(String::as_str)
}

/// How much of the canvas the tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Zoom {
    #[default]
    Whole,
    Double,
    Quadruple,
}

impl Zoom {
    pub fn key(self) -> &'static str {
        match self {
            Zoom::Whole => "whole",
            Zoom::Double => "double",
            Zoom::Quadruple => "quadruple",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Zoom::Whole, Zoom::Double, Zoom::Quadruple]
            .into_iter()
            .find(|zoom| zoom.key() == text)
    }

    fn factor(self) -> i64 {
        match self {
            Zoom::Whole => 1,
            Zoom::Double => 2,
            Zoom::Quadruple => 4,
        }
    }

    pub fn closer(self) -> Self {
        match self {
            Zoom::Whole => Zoom::Double,
            Zoom::Double | Zoom::Quadruple => Zoom::Quadruple,
        }
    }

    pub fn farther(self) -> Self {
        match self {
            Zoom::Whole | Zoom::Double => Zoom::Whole,
            Zoom::Quadruple => Zoom::Double,
        }
    }
}

/// The view box for a zoom centred on `centre`, always inside the canvas.
pub fn view_box_at(zoom: Zoom, centre: (i64, i64)) -> String {
    let (width, height) = (WIDTH / zoom.factor(), HEIGHT / zoom.factor());
    let x = (centre.0 - width / 2).clamp(0, WIDTH - width);
    let y = (centre.1 - height / 2).clamp(0, HEIGHT - height);
    format!("{x} {y} {width} {height}")
}

/// `at=x,y` from an address: whole numbers, else the middle of the canvas.
pub fn parse_centre(text: &str) -> (i64, i64) {
    let middle = (WIDTH / 2, HEIGHT / 2);
    let Some((x, y)) = text.split_once(',') else {
        return middle;
    };
    match (x.trim().parse::<i64>(), y.trim().parse::<i64>()) {
        (Ok(x), Ok(y)) => clamp(x, y),
        _ => middle,
    }
}

/// Why a label on a line was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelRefused {
    TooLong,
    NotPlainText,
}

/// The longest label on a line.
pub const LABEL_LETTERS: usize = 16;

/// One device's place on the diagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub mac: String,
    pub x: i64,
    pub y: i64,
    pub style: Style,
    /// What the admin chose; empty means "from the network".
    pub kind: Option<NodeType>,
    /// Shown on the line to the device it connects to.
    pub link_label: Option<String>,
}

/// The classes a device's shape is drawn with: an offline one gets a dashed
/// outline as well as grey.
pub fn shape_class(online: bool) -> &'static str {
    if online {
        "diagram-shape"
    } else {
        "diagram-shape diagram-off"
    }
}

pub fn link_class(wireless: bool) -> &'static str {
    if wireless {
        "diagram-link diagram-wifi"
    } else {
        "diagram-link"
    }
}

/// How far a link the admin drew bows away from the straight line, so it
/// doesn't hide a cable between the same two devices.
const BOW: f64 = 60.0;

/// The path of a link the admin drew, curved upwards, and the point on it
/// where its label sits. The script does the same sums while dragging.
pub fn own_curve(from: (i64, i64), to: (i64, i64)) -> (String, (i64, i64)) {
    #[allow(clippy::cast_precision_loss)]
    let (x1, y1, x2, y2) = (from.0 as f64, from.1 as f64, to.0 as f64, to.1 as f64);
    let (dx, dy) = (x2 - x1, y2 - y1);
    let long = dx.hypot(dy).max(1.0);
    let (mut px, mut py) = (-dy / long * BOW, dx / long * BOW);
    if py > 0.0 {
        (px, py) = (-px, -py);
    }
    let (mx, my) = (f64::midpoint(x1, x2), f64::midpoint(y1, y2));
    #[allow(clippy::cast_possible_truncation)]
    let whole = |value: f64| value.round() as i64;
    let (cx, cy) = (whole(mx + px), whole(my + py));
    (
        format!("M{} {}Q{cx} {cy} {} {}", from.0, from.1, to.0, to.1),
        (whole(mx + px / 2.0), whole(my + py / 2.0)),
    )
}

pub fn transform(x: i64, y: i64) -> String {
    format!("translate({x} {y})")
}

pub fn view_box() -> String {
    format!("0 0 {WIDTH} {HEIGHT}")
}

/// Keeps a position inside the canvas.
pub fn clamp(x: i64, y: i64) -> (i64, i64) {
    (x.clamp(0, WIDTH), y.clamp(0, HEIGHT))
}

/// Where the next device goes: a grid from the top left, so devices
/// added one after another never sit on top of each other.
pub fn next_spot(taken: usize) -> (i64, i64) {
    let columns = 5;
    let (column, row) = (
        i64::try_from(taken % columns).unwrap_or(0),
        i64::try_from(taken / columns).unwrap_or(0),
    );
    clamp(100 + column * 190, 60 + (row % 9) * 60 + (row / 9) * 20)
}

pub fn list(db: &Connection) -> rusqlite::Result<Vec<Spot>> {
    let mut statement =
        db.prepare("SELECT mac, x, y, style, kind, link_label FROM network_diagram ORDER BY mac")?;
    let rows = statement.query_map([], |row| {
        Ok(Spot {
            mac: row.get(0)?,
            x: row.get(1)?,
            y: row.get(2)?,
            style: Style::parse(&row.get::<_, String>(3)?).unwrap_or_default(),
            kind: row
                .get::<_, Option<String>>(4)?
                .and_then(|kind| NodeType::parse(&kind)),
            link_label: row.get(5)?,
        })
    })?;
    rows.collect()
}

/// Puts a device on the diagram, or moves it (keeping its style unless one
/// is given). Gives whether the device exists.
pub fn put(
    db: &Connection,
    mac: &str,
    x: i64,
    y: i64,
    style: Option<Style>,
) -> rusqlite::Result<bool> {
    let known: i64 = db.query_row(
        "SELECT COUNT(*) FROM network_devices WHERE mac = ?1",
        [mac],
        |row| row.get(0),
    )?;
    if known == 0 {
        return Ok(false);
    }
    let (x, y) = clamp(x, y);
    db.execute(
        "INSERT INTO network_diagram (mac, x, y, style) VALUES (?1, ?2, ?3, COALESCE(?4, 'box'))
         ON CONFLICT (mac) DO UPDATE SET x = ?2, y = ?3, style = COALESCE(?4, style)",
        (mac, x, y, style.map(Style::key)),
    )?;
    Ok(true)
}

/// Sets (or, with `None`, clears) the type chosen for a device. Gives
/// whether the device is on the diagram.
pub fn set_type(db: &Connection, mac: &str, kind: Option<NodeType>) -> rusqlite::Result<bool> {
    let changed = db.execute(
        "UPDATE network_diagram SET kind = ?2 WHERE mac = ?1",
        (mac, kind.map(NodeType::key)),
    )?;
    Ok(changed > 0)
}

/// Sets the label on a device's line: 1 to 16 plain characters; empty
/// clears it. Gives whether the device is on the diagram.
pub fn set_link_label(
    db: &Connection,
    mac: &str,
    label: Option<&str>,
) -> rusqlite::Result<Result<bool, LabelRefused>> {
    let label = label.map(str::trim).filter(|text| !text.is_empty());
    if let Some(text) = label {
        if text.chars().any(char::is_control) {
            return Ok(Err(LabelRefused::NotPlainText));
        }
        if text.chars().count() > LABEL_LETTERS {
            return Ok(Err(LabelRefused::TooLong));
        }
    }
    let changed = db.execute(
        "UPDATE network_diagram SET link_label = ?2 WHERE mac = ?1",
        (mac, label),
    )?;
    Ok(Ok(changed > 0))
}

/// Takes a device off the diagram (it stays on the network).
pub fn take_off(db: &Connection, mac: &str) -> rusqlite::Result<()> {
    db.execute("DELETE FROM network_diagram WHERE mac = ?1", [mac])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn db_with(devices: &[&str]) -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        for (n, mac) in devices.iter().enumerate() {
            db.execute(
                "INSERT INTO network_devices (mac, known, first_seen, last_seen) VALUES (?1, 1, ?2, ?2)",
                (mac, i64::try_from(n).unwrap()),
            )
            .unwrap();
        }
        db
    }

    const A: &str = "02:00:00:00:00:01";
    const B: &str = "02:00:00:00:00:02";

    #[test]
    fn a_device_is_placed_moved_and_styled_inside_the_canvas() {
        let db = db_with(&[A]);
        assert!(put(&db, A, 10, 20, None).unwrap());
        assert_eq!(
            list(&db).unwrap(),
            vec![Spot {
                mac: A.into(),
                x: 10,
                y: 20,
                style: Style::Box,
                kind: None,
                link_label: None,
            }]
        );
        // Moving keeps its style; a style given changes it; far away is kept in.
        assert!(put(&db, A, 5000, -40, Some(Style::Pill)).unwrap());
        assert!(put(&db, A, 7, 8, None).unwrap());
        assert_eq!(
            list(&db).unwrap(),
            vec![Spot {
                mac: A.into(),
                x: 7,
                y: 8,
                style: Style::Pill,
                kind: None,
                link_label: None,
            }]
        );
        assert!(put(&db, A, 5000, -40, None).unwrap());
        let spot = &list(&db).unwrap()[0];
        assert_eq!((spot.x, spot.y), (WIDTH, 0));
    }

    #[test]
    fn a_device_that_is_not_on_the_network_cannot_be_placed() {
        let db = db_with(&[A]);
        assert!(!put(&db, B, 1, 1, None).unwrap());
        assert!(list(&db).unwrap().is_empty());
    }

    #[test]
    fn taking_off_and_forgetting_both_clear_the_spot() {
        let db = db_with(&[A, B]);
        put(&db, A, 1, 1, None).unwrap();
        put(&db, B, 2, 2, None).unwrap();
        take_off(&db, A).unwrap();
        assert_eq!(list(&db).unwrap().len(), 1);
        crate::network::forget(&db, B).unwrap();
        assert!(
            list(&db).unwrap().is_empty(),
            "forgotten devices leave the diagram"
        );
    }

    #[test]
    fn new_devices_never_land_on_each_other() {
        let spots: std::collections::HashSet<(i64, i64)> = (0..60).map(next_spot).collect();
        assert_eq!(spots.len(), 60);
        assert!(
            spots
                .iter()
                .all(|(x, y)| (0..=WIDTH).contains(x) && (0..=HEIGHT).contains(y))
        );
    }

    #[test]
    fn styles_read_back_and_unknown_ones_are_refused() {
        for style in Style::ALL {
            assert_eq!(Style::parse(style.key()), Some(style));
        }
        assert_eq!(Style::parse("star"), None);
    }

    #[test]
    fn the_type_comes_from_the_network_unless_chosen() {
        assert_eq!(node_type(None, Some(Kind::Router), &[]), NodeType::Router);
        assert_eq!(node_type(None, Some(Kind::Switch), &[]), NodeType::Switch);
        assert_eq!(
            node_type(None, Some(Kind::AccessPoint), &[]),
            NodeType::AccessPoint
        );
        assert_eq!(node_type(None, Some(Kind::Wireless), &[]), NodeType::Other);
        assert_eq!(node_type(None, None, &[]), NodeType::Other);
        assert_eq!(
            node_type(Some(NodeType::Printer), Some(Kind::Router), &[]),
            NodeType::Printer
        );
        // What a device says over multicast DNS, only when nothing better.
        let says = |words: &[&str]| words.iter().map(|w| (*w).to_string()).collect::<Vec<_>>();
        assert_eq!(
            node_type(None, None, &says(&["printer"])),
            NodeType::Printer
        );
        assert_eq!(node_type(None, None, &says(&["ssh", "cast"])), NodeType::Tv);
        assert_eq!(node_type(None, None, &says(&["files"])), NodeType::Storage);
        assert_eq!(node_type(None, None, &says(&["homekit"])), NodeType::Other);
        assert_eq!(
            node_type(None, Some(Kind::Router), &says(&["printer"])),
            NodeType::Router
        );
        assert_eq!(
            node_type(Some(NodeType::Server), None, &says(&["printer"])),
            NodeType::Server
        );
        for kind in NodeType::ALL {
            assert_eq!(NodeType::parse(kind.key()), Some(kind));
            assert!(kind.class().ends_with(kind.key()));
        }
        assert_eq!(NodeType::parse("fridge"), None);
    }

    #[test]
    fn a_chosen_type_survives_a_move() {
        let db = db_with(&[A]);
        put(&db, A, 1, 1, None).unwrap();
        assert!(set_type(&db, A, Some(NodeType::Server)).unwrap());
        put(&db, A, 50, 60, Some(Style::Pill)).unwrap();
        assert_eq!(list(&db).unwrap()[0].kind, Some(NodeType::Server));
        assert!(set_type(&db, A, None).unwrap());
        assert_eq!(list(&db).unwrap()[0].kind, None);
        assert!(!set_type(&db, B, Some(NodeType::Tv)).unwrap());
    }

    #[test]
    fn the_address_line_prefers_ipv4() {
        let ips = |list: &[&str]| list.iter().map(|ip| ip.to_string()).collect::<Vec<_>>();
        assert_eq!(
            address_line(&ips(&["2001:db8::1", "192.0.2.7"])),
            Some("192.0.2.7")
        );
        assert_eq!(address_line(&ips(&["2001:db8::1"])), Some("2001:db8::1"));
        assert_eq!(address_line(&[]), None);
    }

    #[test]
    fn an_empty_label_clears_it() {
        let db = db_with(&[A]);
        put(&db, A, 1, 1, None).unwrap();
        assert_eq!(set_link_label(&db, A, Some(" 1G ")).unwrap(), Ok(true));
        assert_eq!(list(&db).unwrap()[0].link_label.as_deref(), Some("1G"));
        assert_eq!(set_link_label(&db, A, Some("  ")).unwrap(), Ok(true));
        assert_eq!(list(&db).unwrap()[0].link_label, None);
        assert_eq!(set_link_label(&db, B, Some("1G")).unwrap(), Ok(false));
    }

    #[test]
    fn a_label_over_16_characters_or_with_control_characters_is_refused() {
        let db = db_with(&[A]);
        put(&db, A, 1, 1, None).unwrap();
        set_link_label(&db, A, Some("VLAN 20")).unwrap().unwrap();
        assert_eq!(
            set_link_label(&db, A, Some("12345678901234567")).unwrap(),
            Err(LabelRefused::TooLong)
        );
        assert_eq!(
            set_link_label(&db, A, Some("a\u{7}b")).unwrap(),
            Err(LabelRefused::NotPlainText)
        );
        assert_eq!(
            set_link_label(&db, A, Some("1234567890123456")).unwrap(),
            Ok(true)
        );
        // Sixteen letters of a wide alphabet still count as sixteen.
        assert_eq!(
            set_link_label(&db, A, Some("\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}")).unwrap(),
            Ok(true)
        );
    }

    #[test]
    fn zoom_stays_inside_the_canvas() {
        assert_eq!(view_box_at(Zoom::Whole, (900, 550)), "0 0 1000 600");
        assert_eq!(view_box_at(Zoom::Double, (900, 550)), "500 300 500 300");
        assert_eq!(view_box_at(Zoom::Double, (0, 0)), "0 0 500 300");
        assert_eq!(view_box_at(Zoom::Quadruple, (500, 300)), "375 225 250 150");
        for zoom in [Zoom::Whole, Zoom::Double, Zoom::Quadruple] {
            for cx in [-5000, 0, 500, 1000, 5000] {
                for cy in [-5000, 0, 300, 600, 5000] {
                    let text = view_box_at(zoom, (cx, cy));
                    let n: Vec<i64> = text.split(' ').map(|v| v.parse().unwrap()).collect();
                    assert!(
                        n[0] >= 0 && n[1] >= 0 && n[0] + n[2] <= WIDTH && n[1] + n[3] <= HEIGHT
                    );
                }
            }
            assert_eq!(Zoom::parse(zoom.key()), Some(zoom));
        }
        assert_eq!(Zoom::parse("huge"), None);
        assert_eq!(parse_centre("900,550"), (900, 550));
        assert_eq!(parse_centre("a,b"), (500, 300));
        assert_eq!(parse_centre("9999,-4"), (1000, 0));
        assert_eq!(Zoom::Whole.closer().closer().closer(), Zoom::Quadruple);
        assert_eq!(Zoom::Quadruple.farther().farther().farther(), Zoom::Whole);
    }

    #[test]
    fn the_type_colour_is_in_the_stylesheet_by_token() {
        let css = include_str!("../../static/bottleship.css");
        for kind in NodeType::ALL {
            let rule = format!(
                ".{} {{ --diagram-type: var(--{}); }}",
                kind.class(),
                kind.colour_token()
            );
            assert!(css.contains(&rule), "missing: {rule}");
        }
    }

    #[test]
    fn every_icon_a_type_uses_is_in_the_sprite() {
        let sprite = include_str!("../../static/icons/ui.svg");
        for kind in NodeType::ALL {
            assert!(
                sprite.contains(&format!("id=\"{}\"", kind.icon())),
                "{}",
                kind.icon()
            );
        }
    }
}
