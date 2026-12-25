//! Network → My diagram: devices arranged by hand on a canvas, each drawn
//! the way the admin chose, with its state live. Server-drawn SVG; a small
//! script adds dragging and arrow keys. Without it every position and style
//! can be set with numbers and buttons, so nothing needs a pointer.

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::network::Listed;
use crate::network::diagram::{
    self, HEIGHT, LABEL_LETTERS, LabelRefused, NodeType, Spot, Style, WIDTH, Zoom,
};
use crate::network::own::{self, OwnLink};
use crate::web::assets::SPRITE_PATH;
use crate::web::pages::common::{answer, redirect, server_error};
use crate::web::pages::network_map::{device_link, is_online, shown_name};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, secondary_button};
use crate::web::{Context, Posted};

/// Where the diagram's forms post, and where they come back to.
pub const SAVE: &str = super::common::ADMIN_NETWORK_DIAGRAM;
const BACK: &str = "/admin/network-map?tab=diagram";

fn style_text(style: Style) -> Text {
    match style {
        Style::Box => Text::DiagramStyleBox,
        Style::Round => Text::DiagramStyleRound,
        Style::Pill => Text::DiagramStylePill,
        Style::Small => Text::DiagramStyleSmall,
    }
}

/// How many letters of a name are drawn on its node.
const NAME_LETTERS: usize = 16;
/// The same on a small node, which is narrower.
const SMALL_NAME_LETTERS: usize = 10;
/// Between the two names a remove button is read out with.
const COMMA: &str = ",\u{a0}";

fn short(name: &str, letters: usize) -> String {
    if name.chars().count() <= letters {
        name.to_string()
    } else {
        let cut: String = name.chars().take(letters - 1).collect();
        [cut.as_str(), "\u{2026}"].concat()
    }
}

pub(super) fn type_text(kind: NodeType) -> Text {
    match kind {
        NodeType::Router => Text::DiagramTypeRouter,
        NodeType::Switch => Text::DiagramTypeSwitch,
        NodeType::AccessPoint => Text::DiagramTypeAccessPoint,
        NodeType::Server => Text::DiagramTypeServer,
        NodeType::Computer => Text::DiagramTypeComputer,
        NodeType::Phone => Text::DiagramTypePhone,
        NodeType::Storage => Text::DiagramTypeStorage,
        NodeType::Tv => Text::DiagramTypeTv,
        NodeType::Printer => Text::DiagramTypePrinter,
        NodeType::Other => Text::DiagramTypeOther,
    }
}

fn shape(style: Style, online: bool) -> Markup {
    let class = diagram::shape_class(online);
    match style {
        Style::Box => {
            html! { rect class=(class) x="-75" y="-24" width="150" height="48" rx="6" {} }
        }
        Style::Round => html! { ellipse class=(class) rx="78" ry="26" {} },
        Style::Pill => {
            html! { rect class=(class) x="-75" y="-24" width="150" height="48" rx="24" {} }
        }
        Style::Small => {
            html! { rect class=(class) x="-50" y="-16" width="100" height="32" rx="4" {} }
        }
    }
}

/// What is drawn inside one device's `g`, on the page and in the download.
fn node_parts(ui: &Ui, device: &Listed, spot: &Spot, at: i64, sprite: &str) -> Markup {
    let online = is_online(device, at);
    let state = ui.t(if online {
        Text::NetworkOnline
    } else {
        Text::NetworkOffline
    });
    let sign = if online { "\u{25cf}" } else { "\u{25cb}" };
    let small = spot.style == Style::Small;
    let kind = diagram::node_type(spot.kind, device.kind, &device.announced);
    let kind_words = ui.t(type_text(kind));
    let title = ui
        .t(Text::DiagramNodeTitle)
        .replacen("{}", &kind_words, 1)
        .replacen("{}", &state, 1);
    let address = if small {
        None
    } else {
        diagram::address_line(&device.ips)
    };
    let icon_at = if small { "-46" } else { "-69" };
    let text_at = if small { "-26" } else { "-47" };
    let (name_y, state_y) = match (small, address.is_some()) {
        (true, _) => ("4", ""),
        (false, true) => ("-6", "19"),
        (false, false) => ("-3", "14"),
    };
    html! {
        title { (title) }
        (shape(spot.style, online))
        use.diagram-icon href=(format!("{sprite}#{}", kind.icon())) x=(icon_at) y="-8" width="16" height="16" aria-hidden="true" {}
        text.diagram-name x=(text_at) y=(name_y) font-size="13" { (short(shown_name(device), if small { SMALL_NAME_LETTERS } else { NAME_LETTERS })) }
        @if let Some(address) = address {
            text.diagram-address x=(text_at) y="8" font-size="10" { (address) }
        }
        @if !small {
            text.diagram-state x=(text_at) y=(state_y) font-size="11" { (sign) (' ') (state) }
        }
    }
}

fn node(ui: &Ui, device: &Listed, spot: &Spot, at: i64) -> Markup {
    let kind = diagram::node_type(spot.kind, device.kind, &device.announced);
    html! {
        a href=(device_link(device)) {
            g class=(kind.node_class()) data-mac=(device.mac) data-x=(spot.x) data-y=(spot.y)
                transform=(diagram::transform(spot.x, spot.y)) tabindex="0" {
                (node_parts(ui, device, spot, at, SPRITE_PATH))
            }
        }
    }
}

/// The middle of the line from `spot` to `up`, where its label sits.
fn middle(spot: &Spot, up: &Spot) -> (i64, i64) {
    ((spot.x + up.x) / 2, (spot.y + up.y) / 2)
}

/// A label on a line: a box in the theme's background so it reads over the
/// line, and the words.
fn line_label(device: &Listed, spot: &Spot, up: &Spot, label: &str) -> Markup {
    let (x, y) = middle(spot, up);
    html! {
        g.diagram-link-label transform=(diagram::transform(x, y)) data-from=(device.mac) data-to=(up.mac) {
            (label_box(label))
        }
    }
}

fn label_box(label: &str) -> Markup {
    // About 6 units a letter at this size, and some air.
    let width = i64::try_from(label.chars().count()).unwrap_or(16) * 6 + 10;
    html! {
        rect x=(-width / 2) y="-9" width=(width) height="18" rx="4" {}
        text y="4" font-size="11" text-anchor="middle" { (label) }
    }
}

/// The panel's part for the links the admin draws: what there is, each with
/// its remove button, and the form for one more.
fn own_links(ui: &Ui, devices: &[Listed], placed: &[(&Listed, &Spot)], own: &[OwnLink]) -> Markup {
    let named = |mac: &str| {
        devices
            .iter()
            .find(|device| device.mac == mac)
            .map_or_else(|| mac.to_string(), |device| shown_name(device).to_string())
    };
    let choose = |name: &str, label: Text, second: bool| {
        let id = ["diagram-own-", name].concat();
        html! {
            label for=(id) { (ui.t(label)) }
            select.text-input id=(id) name=(name) {
                @for (at, (device, _)) in placed.iter().enumerate() {
                    option value=(device.mac) selected[second && at == 1] { (shown_name(device)) }
                }
            }
        }
    };
    html! {
        section.diagram-own-links aria-labelledby="diagram-own-heading" {
            h2 #diagram-own-heading { (ui.t(Text::DiagramOwnHeading)) }
            p.hint { (ui.t(Text::DiagramOwnHint)) }
            @if own.is_empty() {
                p { (ui.t(Text::DiagramOwnNone)) }
            } @else {
                ul.diagram-own-list {
                    @for link in own {
                        li {
                            span {
                                bdi { (named(&link.a)) } (' ') (ui.t(Text::DiagramOwnTo)) (' ') bdi { (named(&link.b)) }
                                @if let Some(label) = &link.label { small { bdi { (label) } } }
                            }
                            form method="post" action=(SAVE) {
                                (hidden_field("do", "unlink"))
                                (hidden_field("mac", &link.a))
                                (hidden_field("to", &link.b))
                                (secondary_button(ui, Text::DiagramOwnRemove, Some((Text::DiagramDeviceLegend, &[named(&link.a), named(&link.b)].join(COMMA)))))
                            }
                        }
                    }
                }
            }
            @if placed.len() > 1 {
                form.diagram-own-add method="post" action=(SAVE) {
                    (hidden_field("do", "link"))
                    (choose("mac", Text::DiagramOwnFromLabel, false))
                    (choose("to", Text::DiagramOwnToLabel, true))
                    label for="diagram-own-label" { (ui.t(Text::DiagramOwnLabelLabel)) }
                    input.text-input type="text" #diagram-own-label name="label" maxlength=(LABEL_LETTERS) autocomplete="off";
                    (secondary_button(ui, Text::DiagramOwnAdd, None))
                }
            }
        }
    }
}

/// The lines between devices and their labels, in drawing order.
fn links<'a>(
    placed: &[(&'a Listed, &'a Spot)],
    by_mac: &std::collections::HashMap<&str, &Spot>,
    own: &[OwnLink],
) -> Markup {
    // The admin's own links whose two ends are both on the diagram.
    let drawn: Vec<_> = own
        .iter()
        .filter_map(|link| {
            let (a, b) = (by_mac.get(link.a.as_str())?, by_mac.get(link.b.as_str())?);
            Some((link, diagram::own_curve((a.x, a.y), (b.x, b.y))))
        })
        .collect();
    html! {
        @for (device, spot) in placed {
            @if let Some(up) = device.uplink.as_deref().and_then(|mac| by_mac.get(mac)) {
                line class=(diagram::link_class(device.kind == Some(crate::integrations::devices::Kind::Wireless)))
                    x1=(spot.x) y1=(spot.y) x2=(up.x) y2=(up.y) data-from=(device.mac) data-to=(up.mac) {}
            }
        }
        @for (device, spot) in placed {
            @if let (Some(label), Some(up)) = (spot.link_label.as_deref(), device.uplink.as_deref().and_then(|mac| by_mac.get(mac))) {
                (line_label(device, spot, up, label))
            }
        }
        @for (link, (path, at)) in &drawn {
            path.diagram-own d=(path) data-a=(link.a) data-b=(link.b) {}
            @if let Some(label) = &link.label {
                g.diagram-link-label transform=(diagram::transform(at.0, at.1)) data-a=(link.a) data-b=(link.b) {
                    (label_box(label))
                }
            }
        }
    }
}

/// How much of the canvas the tab shows (`?zoom=double&at=900,550`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub zoom: Zoom,
    pub centre: (i64, i64),
}

impl View {
    pub fn from_query(zoom: &str, at: &str) -> Self {
        Self {
            zoom: Zoom::parse(zoom).unwrap_or_default(),
            centre: diagram::parse_centre(at),
        }
    }

    fn link(self, zoom: Zoom) -> String {
        if zoom == Zoom::Whole {
            BACK.to_string()
        } else {
            let (x, y) = (self.centre.0.to_string(), self.centre.1.to_string());
            [BACK, "&zoom=", zoom.key(), "&at=", &x, ",", &y].concat()
        }
    }
}

fn zoom_control(ui: &Ui, view: View, text: Text, goes_to: Zoom) -> Markup {
    html! {
        @if goes_to == view.zoom {
            span.diagram-zoom-off { (ui.t(text)) }
        } @else {
            a.button.button-secondary href=(view.link(goes_to)) { (ui.t(text)) }
        }
    }
}

fn label_notice(ui: &Ui, code: &str) -> Markup {
    let words = match code {
        "label_long" => Text::DiagramLinkLabelTooLong,
        "label_plain" => Text::DiagramLinkLabelPlain,
        "link_same" => Text::DiagramOwnSame,
        _ => return html! {},
    };
    notice(ui, NoticeKind::Important, words)
}

/// The tab's body.
pub fn tab(ui: &Ui, devices: &[Listed], spots: &[Spot], own: &[OwnLink], at: i64) -> Markup {
    // The page's own address says how far in it is and what went wrong.
    let query =
        crate::web::form::FormAnswers::parse(ui.here.split_once('?').map_or("", |(_, rest)| rest));
    let view = View::from_query(
        query.get("zoom").unwrap_or_default(),
        query.get("at").unwrap_or_default(),
    );
    let problem = query.get("problem");
    let by_mac: std::collections::HashMap<&str, &Spot> =
        spots.iter().map(|spot| (spot.mac.as_str(), spot)).collect();
    let placed: Vec<(&Listed, &Spot)> = devices
        .iter()
        .filter_map(|device| by_mac.get(device.mac.as_str()).map(|spot| (device, *spot)))
        .collect();
    let loose: Vec<&Listed> = devices
        .iter()
        .filter(|device| !by_mac.contains_key(device.mac.as_str()))
        .collect();
    let add_block = html! {
        h2 { (ui.t(Text::DiagramAddHeading)) }
        @if loose.is_empty() {
            p { (ui.t(Text::DiagramNothingToAdd)) }
        } @else {
            ul.diagram-add {
                @for device in loose {
                    li {
                        (shown_name(device)) (' ')
                        form method="post" action=(SAVE) {
                            (hidden_field("do", "place"))
                            (hidden_field("mac", &device.mac))
                            (secondary_button(ui, Text::DiagramAddButton, Some((Text::DiagramDeviceLegend, shown_name(device)))))
                        }
                    }
                }
            }
        }
    };
    let online = placed
        .iter()
        .filter(|(device, _)| is_online(device, at))
        .count();
    html! {
        @if placed.is_empty() {
            p { (ui.t(Text::DiagramIntro)) }
            p.hint { (ui.t(Text::DiagramHowTo)) }
        }
        @if let Some(code) = problem { (label_notice(ui, code)) }
        @if placed.is_empty() {
            p { (ui.t(Text::DiagramNoneYet)) }
        } @else {
            nav.diagram-tools aria-label=(ui.t(Text::DiagramZoom)) {
                (zoom_control(ui, view, Text::DiagramZoomIn, view.zoom.closer()))
                (' ')
                (zoom_control(ui, view, Text::DiagramZoomOut, view.zoom.farther()))
                (' ')
                (zoom_control(ui, view, Text::DiagramZoomFit, Zoom::Whole))
                (' ')
                a.button.button-secondary href=(crate::web::pages::common::ADMIN_NETWORK_DIAGRAM_SVG)
                    title=(ui.t(Text::DiagramExportHint)) { (ui.t(Text::DiagramExportSvg)) }
                (' ')
                button.button.button-secondary type="button" data-diagram-panel-toggle aria-expanded="true" aria-controls="diagram-panel"
                    data-hide=(ui.t(Text::DiagramPanelHide)) data-show=(ui.t(Text::DiagramPanelShow)) hidden {}
                // The intro and how-to words, out of the way until asked for.
                details.diagram-about {
                    summary { (ui.t(Text::DiagramAbout)) }
                    div {
                        p { (ui.t(Text::DiagramIntro)) }
                        p.hint { (ui.t(Text::DiagramHowTo)) }
                        p.hint { (ui.t(Text::DiagramExportHint)) }
                    }
                }
            }
            div.diagram-workspace data-diagram-workspace {
            div.diagram-stage {
            figure.diagram data-save=(SAVE) {
                svg.diagram-canvas viewBox=(diagram::view_box_at(view.zoom, view.centre)) role="group" aria-label=(ui.t(Text::DiagramCanvasLabel)) {
                    (links(&placed, &by_mac, own))
                    @for (device, spot) in &placed { (node(ui, device, spot, at)) }
                }
                figcaption.hint { (ui.t(Text::DiagramWirelessNote)) }
            }
            }
            aside.diagram-panel #diagram-panel aria-label=(ui.t(Text::DiagramPanelLabel)) {
            dl.diagram-counts {
                div { dt { (ui.t(Text::DiagramOnMap)) } dd { (placed.len()) } }
                div.diagram-count-on { dt { (ui.t(Text::NetworkOnline)) } dd { (online) } }
                div.diagram-count-off { dt { (ui.t(Text::NetworkOffline)) } dd { (placed.len() - online) } }
            }
            p.hint.diagram-pick-hint data-diagram-hint hidden { (ui.t(Text::DiagramPickHint)) }
            (own_links(ui, devices, &placed, own))
            details.diagram-details open {
            summary { (ui.t(Text::DiagramEditHeading)) }
            ul.diagram-edit {
                @for (device, spot) in &placed {
                    li data-mac=(device.mac) {
                        p.diagram-edit-head { strong { (shown_name(device)) } (' ') a href=(device_link(device)) { (ui.t(Text::DiagramDevicePage)) } }
                        form method="post" action=(SAVE) {
                            (hidden_field("do", "move"))
                            (hidden_field("mac", &device.mac))
                            fieldset {
                                legend { (ui.t(Text::DiagramDeviceLegend)) (' ') (shown_name(device)) }
                                label { (ui.t(Text::DiagramLeftLabel)) (' ') input type="number" name="x" min="0" max=(WIDTH) value=(spot.x); }
                                (' ')
                                label { (ui.t(Text::DiagramTopLabel)) (' ') input type="number" name="y" min="0" max=(HEIGHT) value=(spot.y); }
                                (' ')
                                label { (ui.t(Text::DiagramStyleLabel)) (' ')
                                    select name="style" {
                                        @for style in Style::ALL {
                                            option value=(style.key()) selected[style == spot.style] { (ui.t(style_text(style))) }
                                        }
                                    }
                                }
                                (' ')
                                (secondary_button(ui, Text::DiagramMoveButton, None))
                            }
                        }
                        form method="post" action=(SAVE) {
                            (hidden_field("do", "type"))
                            (hidden_field("mac", &device.mac))
                            label { (ui.t(Text::DiagramType)) (' ')
                                select name="kind" {
                                    option value="" selected[spot.kind.is_none()] { (ui.t(Text::DiagramTypeAuto)) }
                                    @for kind in NodeType::ALL {
                                        option value=(kind.key()) selected[Some(kind) == spot.kind] { (ui.t(type_text(kind))) }
                                    }
                                }
                            }
                            (' ')
                            (secondary_button(ui, Text::DiagramTypeButton, Some((Text::DiagramDeviceLegend, shown_name(device)))))
                        }
                        @if device.uplink.as_deref().is_some_and(|mac| by_mac.contains_key(mac)) {
                            form method="post" action=(SAVE) {
                                (hidden_field("do", "label"))
                                (hidden_field("mac", &device.mac))
                                label { (ui.t(Text::DiagramLinkLabel)) (' ')
                                    input type="text" name="label" maxlength=(LABEL_LETTERS) value=[spot.link_label.as_deref()] aria-describedby="diagram-label-hint";
                                }
                                (' ')
                                (secondary_button(ui, Text::DiagramLinkLabelButton, Some((Text::DiagramDeviceLegend, shown_name(device)))))
                            }
                        }
                        form method="post" action=(SAVE) {
                            (hidden_field("do", "remove"))
                            (hidden_field("mac", &device.mac))
                            (secondary_button(ui, Text::DiagramRemoveButton, Some((Text::DiagramDeviceLegend, shown_name(device)))))
                        }
                    }
                }
            }
            p.hint id="diagram-label-hint" { (ui.t(Text::DiagramLinkLabelHint)) }
            }
            (add_block)
            }
            }
        }
        @if placed.is_empty() { (add_block) }
        script src=(crate::web::assets::NETWORK_DIAGRAM_SCRIPT_PATH) defer {}
    }
}

fn label_code(why: LabelRefused) -> &'static str {
    match why {
        LabelRefused::TooLong => "label_long",
        LabelRefused::NotPlainText => "label_plain",
    }
}

/// `POST /admin/network/diagram`: place, move, restyle or take off one
/// device. With `ajax=1` (the script's drags) it answers 204, else it goes
/// back to the tab.
pub async fn save(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let ajax = answer(&answers, "ajax") == "1";
    let back = || {
        if ajax {
            StatusCode::NO_CONTENT.into_response()
        } else {
            redirect(BACK)
        }
    };
    let Some(mac) = crate::integrations::devices::mac(answer(&answers, "mac")) else {
        return back();
    };
    let action = answer(&answers, "do").to_string();
    let number = |name: &str| answer(&answers, name).trim().parse::<i64>().ok();
    let (x, y) = (number("x"), number("y"));
    let style = Style::parse(answer(&answers, "style"));
    let kind_text = answer(&answers, "kind").to_string();
    let label_text = answer(&answers, "label").to_string();
    let other = crate::integrations::devices::mac(answer(&answers, "to"));
    let done = context
        .state
        .db
        .call(move |db| {
            match action.as_str() {
                "place" => {
                    let taken = diagram::list(db)?.len();
                    let (px, py) = diagram::next_spot(taken);
                    diagram::put(db, &mac, px, py, None)?;
                }
                "move" => {
                    if let (Some(x), Some(y)) = (x, y) {
                        diagram::put(db, &mac, x, y, style)?;
                    }
                }
                // Empty means "from the network"; a made-up type changes nothing.
                "type" => {
                    if kind_text.is_empty() {
                        diagram::set_type(db, &mac, None)?;
                    } else if let Some(kind) = NodeType::parse(&kind_text) {
                        diagram::set_type(db, &mac, Some(kind))?;
                    }
                }
                "label" => {
                    if let Err(why) = diagram::set_link_label(db, &mac, Some(&label_text))? {
                        return Ok(Some(label_code(why)));
                    }
                }
                "link" => {
                    if let Some(other) = &other {
                        if *other == mac {
                            return Ok(Some("link_same"));
                        }
                        if let Err(why) = own::add_link(db, &mac, other, &label_text)? {
                            return Ok(Some(label_code(why)));
                        }
                    }
                }
                "unlink" => {
                    if let Some(other) = &other {
                        own::remove_link(db, &mac, other)?;
                    }
                }
                "remove" => diagram::take_off(db, &mac)?,
                _ => {}
            }
            Ok(None)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Some(code)) if !ajax => redirect(&[BACK, "&problem=", code].concat()),
        Ok(_) => back(),
    }
}

/// The icon sprite, to copy the symbols a download uses into the file.
const SPRITE: &str = include_str!("../../../static/icons/ui.svg");

/// The sprite's `<symbol>` with this id, whole.
fn symbol(id: &str) -> Option<&'static str> {
    let at = SPRITE.find(&format!("id=\"{id}\""))?;
    let start = SPRITE[..at].rfind("<symbol")?;
    let end = SPRITE[start..].find("</symbol>")? + start + "</symbol>".len();
    SPRITE.get(start..end)
}

/// The whole diagram as one self-contained SVG file: no links, no script,
/// nothing fetched from anywhere.
fn export_document(
    ui: &Ui,
    devices: &[Listed],
    spots: &[Spot],
    own: &[OwnLink],
    at: i64,
    palette: &crate::theme::manifest::Palette,
) -> String {
    let by_mac: std::collections::HashMap<&str, &Spot> =
        spots.iter().map(|spot| (spot.mac.as_str(), spot)).collect();
    let placed: Vec<(&Listed, &Spot)> = devices
        .iter()
        .filter_map(|device| by_mac.get(device.mac.as_str()).map(|spot| (device, *spot)))
        .collect();
    let mut used: Vec<&str> = placed
        .iter()
        .map(|(device, spot)| diagram::node_type(spot.kind, device.kind, &device.announced).icon())
        .collect();
    used.sort_unstable();
    used.dedup();
    let symbols: String = used.into_iter().filter_map(symbol).collect();
    let picture = html! {
        svg xmlns="http://www.w3.org/2000/svg" viewBox=(diagram::view_box()) width=(WIDTH) height=(HEIGHT) role="img" aria-label=(ui.t(Text::DiagramCanvasLabel)) {
            title { (ui.t(Text::DiagramCanvasLabel)) }
            defs { (maud::PreEscaped(symbols)) }
            style { (maud::PreEscaped(diagram::export_css(palette))) }
            rect.diagram-bg width=(WIDTH) height=(HEIGHT) {}
            (links(&placed, &by_mac, own))
            @for (device, spot) in &placed {
                @let kind = diagram::node_type(spot.kind, device.kind, &device.announced);
                g class=(kind.node_class()) transform=(diagram::transform(spot.x, spot.y)) {
                    (node_parts(ui, device, spot, at, ""))
                }
            }
        }
    };
    [diagram::XML_HEADER, &picture.into_string(), "\n"].concat()
}

/// `GET /admin/network-map/diagram.svg`: the diagram as a picture to keep,
/// in the colours of the theme this site uses now.
pub async fn export_svg(_who: AdminSession, context: Context) -> Response {
    let found = context
        .state
        .db
        .read(move |db| {
            Ok((
                crate::network::list(db, None)?,
                diagram::list(db)?,
                own::links(db)?,
            ))
        })
        .await;
    let (devices, spots, links) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(found) => found,
    };
    let ui = Ui::current();
    let (manifest, _) = crate::web::theme::resolve_theme(&context, &ui.theme).await;
    let palette = match ui.shell.mode {
        crate::auth::ViewMode::Light => &manifest.light,
        _ => manifest.dark.as_ref().unwrap_or(&manifest.light),
    };
    let body = export_document(&ui, &devices, &spots, &links, crate::web::now(), palette);
    crate::web::with_download_policy(
        (
            [
                (header::CONTENT_TYPE, "image/svg+xml"),
                (header::CONTENT_DISPOSITION, diagram::DOWNLOAD_DISPOSITION),
            ],
            body,
        )
            .into_response(),
    )
}
