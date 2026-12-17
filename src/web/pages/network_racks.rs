//! Network → Racks (S4): each rack drawn unit by unit, with what is mounted
//! in it, a state light for a device Bottleship knows, a count of free
//! units, and the forms to add, mount and remove. Server-drawn, no script.
//! Every unit is also in the plain list under each rack, for a screen reader.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::machines::words;
use crate::network::Listed;
use crate::network::racks::{self, Mount, Rack, Refused};
use crate::web::Posted;
use crate::web::now;
use crate::web::pages::common::{ADMIN_NETWORK_RACKS, answer, redirect, server_error};
use crate::web::pages::network_map::{is_online, shown_name};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, TextField, Ui, hidden_field, notice, secondary_button, text_field,
};

const BACK: &str = "/admin/network-map?tab=racks";

/// What a plate says: the device's name (or the label), and its state.
fn plate(ui: &Ui, mount: &Mount, devices: &[Listed], at: i64) -> Markup {
    let device = mount
        .mac
        .as_deref()
        .and_then(|mac| devices.iter().find(|device| device.mac == mac));
    let name = if mount.label.is_empty() {
        device.map_or("", |device| shown_name(device))
    } else {
        mount.label.as_str()
    };
    html! {
        @if let Some(device) = device {
            @let online = is_online(device, at);
            span.rack-light.rack-up[online] aria-hidden="true" { (if online { "\u{25cf}" } else { "\u{25cb}" }) }
            span.rack-name { (name) }
            span.rack-state { (ui.t(if online { Text::NetworkOnline } else { Text::NetworkOffline })) }
        } @else {
            span.rack-name { (name) }
        }
    }
}

fn rack_box(ui: &Ui, rack: &Rack, mounts: &[Mount], devices: &[Listed], at: i64) -> Markup {
    let mine: Vec<&Mount> = mounts
        .iter()
        .filter(|mount| mount.rack_id == rack.id)
        .collect();
    let free = racks::free_units(rack, mounts);
    html! {
        section.rack {
            h3 { (rack.name) }
            p.rack-free { (ui.t(Text::RackFree { free, units: rack.units })) }
            div.rack-frame {
                ol.rack-numbers aria-hidden="true" {
                    @for unit in (1..=rack.units).rev() { li { (unit) } }
                }
                div.rack-grid {
                    @for unit in (1..=rack.units).rev() {
                        @if !mine.iter().any(|mount| mount.start_u <= unit && unit < mount.start_u + mount.height_u) {
                            div class=(words::rack_empty_class(rack.units, unit)) { (ui.t(Text::RackEmptyUnit)) }
                        }
                    }
                    @for mount in &mine {
                        div class=(words::rack_plate_class(rack.units, mount.start_u, mount.height_u)) {
                            (plate(ui, mount, devices, at))
                        }
                    }
                }
            }
            ul.rack-list {
                @for mount in &mine {
                    li {
                        (plate(ui, mount, devices, at))
                        form method="post" action=(ADMIN_NETWORK_RACKS) {
                            (hidden_field("do", "unmount"))
                            (hidden_field("mount", &mount.id.to_string()))
                            (secondary_button(ui, Text::RackRemoveButton, None))
                        }
                    }
                }
            }
            details {
                summary { (ui.t(Text::RackMountHeading)) }
                form method="post" action=(ADMIN_NETWORK_RACKS) {
                    (hidden_field("do", "mount"))
                    (hidden_field("rack", &rack.id.to_string()))
                    (text_field(ui, &TextField { name: "label", label: Text::RackMountLabel, hint: None, value: "", problem: None, autocomplete: "off", input: InputKind::Text }))
                    p {
                        label for=(format!("rack-device-{}", rack.id)) { (ui.t(Text::RackMountDevice)) }
                        (' ')
                        select id=(format!("rack-device-{}", rack.id)) name="mac" {
                            option value="" { (ui.t(Text::RackMountNoDevice)) }
                            @for device in devices { option value=(device.mac) { (shown_name(device)) } }
                        }
                    }
                    (text_field(ui, &TextField { name: "start", label: Text::RackMountStart, hint: None, value: "1", problem: None, autocomplete: "off", input: InputKind::Text }))
                    (text_field(ui, &TextField { name: "height", label: Text::RackMountHeight, hint: None, value: "1", problem: None, autocomplete: "off", input: InputKind::Text }))
                    (secondary_button(ui, Text::RackMountButton, None))
                }
            }
            form method="post" action=(ADMIN_NETWORK_RACKS) {
                (hidden_field("do", "delete"))
                (hidden_field("rack", &rack.id.to_string()))
                (secondary_button(ui, Text::RackDeleteButton, None))
            }
        }
    }
}

/// The tab's body.
pub fn tab(
    ui: &Ui,
    devices: &[Listed],
    racks: &[Rack],
    mounts: &[Mount],
    said: Option<&str>,
    at: i64,
) -> Markup {
    let message = match said {
        Some("done") => Some((NoticeKind::Done, Text::RackDone)),
        Some("room") => Some((NoticeKind::Important, Text::RackNoRoom)),
        Some("nothing") => Some((NoticeKind::Important, Text::RackNothing)),
        Some("name") => Some((NoticeKind::Important, Text::RackNameBad)),
        Some("size") => Some((NoticeKind::Important, Text::RackSizeBad)),
        Some("many") => Some((NoticeKind::Important, Text::RackTooMany)),
        _ => None,
    };
    html! {
        p { (ui.t(Text::RacksIntro)) }
        @if let Some((kind, text)) = message { (notice(ui, kind, text)) }
        @if racks.is_empty() { p { (ui.t(Text::RacksNone)) } }
        @for rack in racks { (rack_box(ui, rack, mounts, devices, at)) }
        h3 { (ui.t(Text::RackAddHeading)) }
        form method="post" action=(ADMIN_NETWORK_RACKS) {
            (hidden_field("do", "add"))
            (text_field(ui, &TextField { name: "name", label: Text::RackNameLabel, hint: None, value: "", problem: None, autocomplete: "off", input: InputKind::Text }))
            (text_field(ui, &TextField { name: "units", label: Text::RackUnitsLabel, hint: None, value: "12", problem: None, autocomplete: "off", input: InputKind::Text }))
            (secondary_button(ui, Text::RackAddButton, None))
        }
    }
}

fn code(refused: Refused) -> &'static str {
    match refused {
        Refused::NameMissing => "name",
        Refused::BadSize => "size",
        Refused::TooMany => "many",
        Refused::NoSuchRack | Refused::NoRoom => "room",
        Refused::NothingToMount => "nothing",
    }
}

/// `POST /admin/network/racks`: add or remove a rack, mount or take out.
pub async fn save(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let action = answer(&answers, "do").to_string();
    let number = |name: &str| answer(&answers, name).trim().parse::<i64>().ok();
    let (rack, mount, start, height, units) = (
        number("rack"),
        number("mount"),
        number("start"),
        number("height"),
        number("units"),
    );
    let name = answer(&answers, "name").to_string();
    let label = answer(&answers, "label").to_string();
    let mac = crate::integrations::devices::mac(answer(&answers, "mac"));
    let at = now();
    let done = context
        .state
        .db
        .call(move |db| {
            let outcome = match action.as_str() {
                "add" => racks::add_rack(db, &name, units.unwrap_or(0), at)?.map(|_| ()),
                "delete" => {
                    if let Some(rack) = rack {
                        racks::delete_rack(db, rack)?;
                    }
                    Ok(())
                }
                "mount" => racks::add_mount(
                    db,
                    rack.unwrap_or(0),
                    start.unwrap_or(0),
                    height.unwrap_or(0),
                    &label,
                    mac.as_deref(),
                )?,
                "unmount" => {
                    if let Some(mount) = mount {
                        racks::remove_mount(db, mount)?;
                    }
                    Ok(())
                }
                _ => Ok(()),
            };
            Ok(outcome)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Ok(())) => redirect(&[BACK, "&rack_notice=done"].concat()),
        Ok(Err(refused)) => redirect(&[BACK, "&rack_notice=", code(refused)].concat()),
    }
}
