//! Settings → Notifications, at the top: everything that can alert you, in
//! one list (2026-12-18; it was Status → Alerts' "every rule"). Each row
//! says what it is, whether it is on, and links to where it is changed;
//! nothing is changed here.

use maud::{Markup, html};

use crate::web::pages::common::{
    ADMIN_CONNECTIONS_EDIT, ADMIN_CONTAINER_ALERTS, ADMIN_NETWORK_DEVICE, ADMIN_STATUS_HEARTBEATS,
    ADMIN_TILE_HISTORY, ADMIN_UPTIME, MACHINES_ONE,
};
use crate::web::pieces::chips::{self, State};
use crate::web::text::Text;
use crate::web::ui::Ui;

/// One rule that can raise an alert.
struct Row {
    what: Text,
    name: String,
    detail: String,
    /// Where it is changed, if it can be.
    href: Option<String>,
    on: bool,
}

/// What the list is made from, read in one go.
pub struct Found {
    /// Paired hosts, as (id, name): each has its own limits.
    limits: Vec<(String, String)>,
    containers: Vec<crate::machines::alert_rules::Saved>,
    numbers: Vec<crate::history::rules::NamedRule>,
    /// Frigate connections with zones picked: id, name, how many.
    cameras: Vec<(i64, String, i64)>,
    /// Devices told when they go offline: hardware address and name.
    devices: Vec<(String, String)>,
    checks: usize,
    beats: usize,
}

/// Reads everything the list shows.
pub fn read(db: &rusqlite::Connection, at: i64) -> rusqlite::Result<Found> {
    Ok(Found {
        limits: crate::machines::list(db)?
            .into_iter()
            .filter(|machine| machine.paired_at.is_some())
            .map(|machine| (machine.id, machine.name))
            .collect(),
        containers: crate::machines::alert_rules::list(db)?,
        numbers: crate::history::rules::all_named(db)?,
        cameras: crate::integrations::cameras::watched(db)?,
        devices: crate::network::watched::list(db)?,
        checks: crate::uptime::monitors(db, at)?.len(),
        beats: crate::uptime::heartbeats::list(db)?.len(),
    })
}

/// The section, with the domain check's switch as it is now.
pub fn section(ui: &Ui, found: &Found, domain_on: bool) -> Markup {
    let mut rows: Vec<Row> = Vec::new();
    for (id, name) in &found.limits {
        rows.push(Row {
            what: Text::StatusRuleLimits,
            name: name.clone(),
            detail: ui.t(Text::StatusRuleLimitsDetail).into_owned(),
            href: Some(crate::web::pages::admin_machines::panel_address(
                MACHINES_ONE,
                id,
                false,
                None,
            )),
            on: true,
        });
    }
    for saved in &found.containers {
        rows.push(Row {
            what: Text::StatusAlertContainer,
            name: saved.rule.name().to_string(),
            detail: String::new(),
            href: Some(ADMIN_CONTAINER_ALERTS.to_string()),
            on: saved.enabled,
        });
    }
    for (_, above, value, minutes, _, tile, name) in &found.numbers {
        rows.push(Row {
            what: Text::StatusAlertNumber,
            name: name.clone(),
            detail: number_rule_words(ui, *above, *value, *minutes),
            href: Some([ADMIN_TILE_HISTORY, "?id=", &tile.to_string()].concat()),
            on: true,
        });
    }
    for (id, name, zones) in &found.cameras {
        rows.push(Row {
            what: Text::AlertRulesCameras,
            name: name.clone(),
            detail: ui.t_with(Text::AlertRulesCamerasDetail, &zones.to_string()),
            href: Some([ADMIN_CONNECTIONS_EDIT, "?id=", &id.to_string(), "#zones"].concat()),
            on: true,
        });
    }
    for (mac, name) in &found.devices {
        rows.push(Row {
            what: Text::AlertRulesDevice,
            name: name.clone(),
            detail: ui.t(Text::AlertRulesDeviceDetail).into_owned(),
            href: Some([ADMIN_NETWORK_DEVICE, "?mac=", mac].concat()),
            on: true,
        });
    }
    rows.push(Row {
        what: Text::StatusRuleChecks,
        name: ui.t_with(Text::StatusRuleChecksCount, &found.checks.to_string()),
        detail: ui.t(Text::StatusRuleChecksDetail).into_owned(),
        href: Some(ADMIN_UPTIME.to_string()),
        on: true,
    });
    rows.push(Row {
        what: Text::StatusTabHeartbeats,
        name: ui.t_with(Text::StatusRuleChecksCount, &found.beats.to_string()),
        detail: ui.t(Text::StatusRuleBeatsDetail).into_owned(),
        href: Some(ADMIN_STATUS_HEARTBEATS.to_string()),
        on: true,
    });
    rows.push(Row {
        what: Text::AlertRulesCertificates,
        name: ui.t(Text::AlertRulesCertificatesName).into_owned(),
        detail: ui.t(Text::AlertRulesCertificatesDetail).into_owned(),
        // Always on: only which places get it is chosen, below.
        href: None,
        on: true,
    });
    rows.push(Row {
        what: Text::AlertRulesDomain,
        name: ui.t(Text::AlertRulesDomainName).into_owned(),
        detail: ui.t(Text::AlertRulesDomainDetail).into_owned(),
        href: Some("#alerts-domain".to_string()),
        on: domain_on,
    });
    html! {
        (crate::web::ui::section(ui, "alert-rules", Text::AlertRulesHeading, Some(html! { (ui.t(Text::AlertRulesIntro)) }), html! {
            div.table-wrap {
                table.wide-table {
                    thead { tr {
                        th scope="col" { (ui.t(Text::StatusAlertColumnWhat)) }
                        th scope="col" { (ui.t(Text::StatusBeatColumnName)) }
                        th scope="col" { (ui.t(Text::StatusAlertColumnDetail)) }
                        th scope="col" { (ui.t(Text::AlertRulesColumnState)) }
                        th scope="col" { (ui.t(Text::StatusAlertColumnChange)) }
                    } }
                    tbody {
                        @for row in &rows {
                            tr {
                                td { (ui.t(row.what)) }
                                th.cell-wrap scope="row" { (row.name) }
                                td.cell-wrap { (row.detail) }
                                td {
                                    @if row.on {
                                        (chips::state(State::Good, &ui.t(Text::AlertRulesOn)))
                                    } @else {
                                        (chips::state(State::Paused, &ui.t(Text::AlertRulesOff)))
                                    }
                                }
                                td {
                                    @match &row.href {
                                        Some(href) => a href=(href) { (ui.t(Text::StatusRuleChange)) span.visually-hidden { (' ') (row.name) } },
                                        None => ('\u{2013}'),
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }))
    }
}

/// "Above 90 for 5 minutes".
fn number_rule_words(ui: &Ui, above: bool, value: f64, minutes: i64) -> String {
    let side = if above {
        Text::StatusRuleAbove
    } else {
        Text::StatusRuleBelow
    };
    let value = if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    };
    [
        ui.t_with(side, &value),
        ui.t_with(
            Text::StatusRuleFor,
            &crate::uptime::duration_words(minutes * 60),
        ),
    ]
    .join(crate::machines::words::SPACE)
}
