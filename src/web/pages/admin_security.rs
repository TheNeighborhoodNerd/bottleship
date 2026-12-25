//! Settings → Security (step 50b, `f144`): what Suricata flagged on the
//! network, through a machine's Ghostship. Admins only: addresses and what
//! devices at home did are household members' data.
//!
//! Every rule name, category and protocol here came from Suricata's log and
//! is untrusted: it is only ever put in the page as text (maud escapes it),
//! never as markup.

use std::collections::HashMap;

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, Session, TwoStepAdminSession, record_admin_change};
use crate::security::{self, Floor, MuteFor, MuteWhat, Named};
use crate::web::clock::Moment;
use crate::web::pages::common::{
    ADMIN_MACHINES, ADMIN_SECURITY, ADMIN_SECURITY_FLOOR, ADMIN_SECURITY_MUTE,
    ADMIN_SECURITY_UNMUTE, answer, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    Choice, InputKind, NoticeKind, Problem, TextField, Ui, choices, comma_list, hidden_field,
    notice, page, problem_list, screen_reader_context, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

fn when(ui: &Ui, at: i64) -> Markup {
    let moment = Moment::in_zone(at, &ui.time_zone);
    html! { time datetime=(moment.machine) { (moment.shown) } }
}

fn severity_text(severity: i64) -> Text {
    match severity {
        1 => Text::SecuritySeverityHigh,
        2 => Text::SecuritySeverityMedium,
        3 => Text::SecuritySeverityLow,
        0 => Text::SecuritySeverityNone,
        _ => Text::SecuritySeverityInfo,
    }
}

fn floor_text(floor: Floor) -> Text {
    match floor {
        Floor::High => Text::SecurityFloorHigh,
        Floor::Medium => Text::SecurityFloorMedium,
        Floor::Low => Text::SecurityFloorLow,
        Floor::Everything => Text::SecurityFloorEverything,
    }
}

/// An address, with its device's name from the network map when it has one.
fn address(ui: &Ui, ip: Option<&str>, port: Option<i64>, names: &HashMap<String, Named>) -> Markup {
    let named = ip
        .and_then(|ip| names.get(ip))
        .and_then(|d| d.name.as_deref());
    html! {
        @match ip {
            None => { span.hint { (ui.t(Text::SecurityNoAddress)) } }
            Some(ip) => {
                @if let Some(name) = named {
                    strong { (name) } br;
                }
                code { (ip) }
                @if let Some(port) = port {
                    (' ') span.hint { (ui.t(Text::SecurityPortWord)) (' ') (port) }
                }
            }
        }
    }
}

/// Which list the page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Recent,
    Rule,
    Device,
}

impl View {
    fn key(self) -> &'static str {
        match self {
            Self::Recent => "recent",
            Self::Rule => "rule",
            Self::Device => "device",
        }
    }

    fn parse(key: &str) -> Self {
        [Self::Rule, Self::Device]
            .into_iter()
            .find(|view| view.key() == key)
            .unwrap_or(Self::Recent)
    }

    /// The view's address, keeping the port it is filtered to.
    fn link(self, port: Option<u16>) -> String {
        let mut link = [ADMIN_SECURITY, "?view=", self.key()].concat();
        if let Some(port) = port {
            link.push_str("&port=");
            link.push_str(&port.to_string());
        }
        link
    }
}

struct Found {
    floor: Floor,
    health: Vec<security::Health>,
    recent: Vec<security::Recent>,
    rules: Vec<security::ByRule>,
    devices: Vec<security::ByDevice>,
    mutes: Vec<security::Mute>,
    names: HashMap<String, Named>,
    full: Vec<String>,
}

/// `GET /admin/security`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    if let Some(refused) = super::admin_features::off(&context, |on| on.security).await {
        return refused;
    }
    let message = match context.query.get("notice") {
        Some("floor") => Some(Text::SecurityFloorSaved),
        Some("muted") => Some(Text::SecurityMutedNotice),
        Some("unmuted") => Some(Text::SecurityUnmutedNotice),
        _ => None,
    };
    let view = View::parse(context.query.get("view").unwrap_or(""));
    // Filtered to one port (#75, the watchdog's "open door" links here). A
    // port that isn't one is said, and every port shown.
    let typed_port = context.query.get("port").filter(|typed| !typed.is_empty());
    let port = typed_port.and_then(security::parse_port);
    let bad_port = typed_port.is_some() && port.is_none();
    let at = now();
    let found = context
        .state
        .db
        .read(move |db| {
            Ok(Found {
                floor: security::floor(db)?,
                health: security::health(db, at)?,
                recent: security::recent(db, port)?,
                rules: security::by_rule(db, port)?,
                devices: security::by_device(db, port)?,
                mutes: security::mutes(db, at)?,
                names: security::names(db)?,
                full: security::full(db)?,
            })
        })
        .await;
    let found = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(found) => found,
    };
    let ui = Ui::current();
    let floor_choices: Vec<Choice> = Floor::ALL
        .into_iter()
        .map(|floor| Choice {
            value: floor.key(),
            label: floor_text(floor),
        })
        .collect();
    // Nothing has arrived at all: not a view narrowed to one port, which
    // keeps its "all ports" link (review of #239).
    let empty = port.is_none()
        && !bad_port
        && found.health.is_empty()
        && found.recent.is_empty()
        && found.rules.is_empty();
    let can_change = matches!(context.session, Some(Session::TwoStepAdmin(_)));
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::SecurityTitle), crate::web::ui::PageHead::lead(ui.t(Text::SecurityIntro)).more(ui.t(Text::SecurityIntroMore))))
        @if let Some(text) = message {
            (notice(&ui, NoticeKind::Done, text))
        }
        @if !can_change {
            (crate::web::ui::two_factor_gate(&ui, Text::SecurityNeedsTwoStep))
        }
        @if !found.full.is_empty() {
            p.notice.notice-important {
                strong.notice-label { (ui.t(Text::NoticeImportant)) }
                (' ') (ui.t(Text::SecurityFullNotice)) (' ')
                (comma_list(&found.full.iter().map(String::as_str).collect::<Vec<_>>()))
            }
        }
        // One empty state, with the way to start (#201: there were two
        // levels of "nothing yet", and view links with nothing to sort).
        @if empty {
            (crate::web::ui::empty_state(&ui, Text::SecurityNoAlerts, Text::SecurityEmpty, Some(ADMIN_MACHINES)))
        }
        @if !found.health.is_empty() {
            (crate::web::ui::section(&ui, "security-health", Text::SecurityHealthHeading, None, html! {
                (health_table(&ui, &found.health))
            }))
        }
        (crate::web::ui::section(&ui, "security-alerts", Text::SecurityAlertsHeading, None, html! {
            @if let Some(port) = port {
                p.notice role="status" {
                    (ui.t(Text::SecurityPortFilter { port })) (' ')
                    a href=(view.link(None)) { (ui.t(Text::SecurityPortAll)) }
                }
            }
            @if bad_port {
                p.notice.notice-important role="status" {
                    strong.notice-label { (ui.t(Text::NoticeImportant)) }
                    (' ') (ui.t(Text::SecurityPortBad))
                }
            }
            // The same tabs as every page with views (ui::tabs, #234).
            @let links = [
                (View::Recent.link(port), Text::SecurityViewRecent),
                (View::Rule.link(port), Text::SecurityViewRule),
                (View::Device.link(port), Text::SecurityViewDevice),
            ];
            @let tabs: Vec<(&str, Text)> = links.iter().map(|(link, text)| (link.as_str(), *text)).collect();
            (crate::web::ui::tabs(&ui, Text::SecurityViewsLabel, &tabs, &view.link(port)))
            @match view {
                View::Recent => { (recent_table(&ui, &found.recent, &found.names)) }
                View::Rule => { (rule_table(&ui, &found.rules)) }
                View::Device => { (device_table(&ui, &found.devices, &found.names)) }
            }
        }))
        (crate::web::ui::section(&ui, "security-mutes", Text::SecurityMutesHeading, Some(html! { (ui.t(Text::SecurityMutesIntro)) }), html! {
            @if found.mutes.is_empty() {
                p.hint { (ui.t(Text::SecurityNoMutes)) }
            } @else {
                ul {
                    @for mute in &found.mutes {
                        li {
                            @let what = match mute.what {
                                MuteWhat::Rule => Text::SecurityMuteRuleWord,
                                MuteWhat::Device | MuteWhat::Address => Text::SecurityMuteDeviceWord,
                            };
                            (ui.t(what)) (' ') strong { (mute.label) } (' ')
                            @match mute.until {
                                Some(until) => { (ui.t(Text::SecurityMutedUntil)) (' ') (when(&ui, until)) }
                                None => { (ui.t(Text::SecurityMutedForGood)) }
                            }
                            br;
                            span.hint { (ui.t(Text::SecurityReasonWord)) (' ') (mute.reason) }
                            form method="post" action=(ADMIN_SECURITY_UNMUTE) novalidate {
                                (hidden_field("id", &mute.id.to_string()))
                                (secondary_button(&ui, Text::SecurityUnmuteButton, Some((Text::ForName, &mute.label))))
                            }
                        }
                    }
                }
            }
        }))
        (crate::web::ui::section(&ui, "security-floor", Text::SecurityFloorHeading, Some(html! { (crate::web::ui::linked(&ui, Text::SecurityFloorIntro, crate::web::pages::common::ADMIN_ALERTS_PAGE)) }), html! {
            (crate::web::ui::gated(&ui, can_change, html! {
                form method="post" action=(ADMIN_SECURITY_FLOOR) novalidate {
                    (choices(&ui, "floor", Text::SecurityFloorLegend, &floor_choices, found.floor.key()))
                    (submit_button(&ui, Text::SecurityFloorButton))
                }
            }))
        }))
    };
    page(&ui, Text::SecurityTitle, false, main)
}

fn health_table(ui: &Ui, health: &[security::Health]) -> Markup {
    html! {
        div.table-wrap tabindex="0" role="region" aria-label=(ui.t(Text::SecurityHealthHeading)) {
            table {
                thead { tr {
                    th scope="col" { (ui.t(Text::SecurityColMachine)) }
                    th scope="col" { (ui.t(Text::SecurityColState)) }
                    th scope="col" { (ui.t(Text::SecurityColDropped)) }
                    th scope="col" { (ui.t(Text::SecurityColRules)) }
                    th scope="col" { (ui.t(Text::SecurityColRulesAge)) }
                    th scope="col" { (ui.t(Text::SecurityColReport)) }
                } }
                tbody {
                    @for machine in health {
                        tr {
                            th scope="row" { (machine.machine) }
                            td {
                                @if machine.stale {
                                    span.status-light.status-unknown { (ui.t(Text::SecurityStale)) }
                                } @else if machine.stopped {
                                    span.status-light.status-down { (ui.t(Text::SecurityStopped)) }
                                } @else {
                                    span.status-light.status-up { (ui.t(Text::SecurityRunning)) }
                                }
                            }
                            td {
                                @let hundredths = hundredths(machine.dropped_percent);
                                (ui.t(Text::SecurityDroppedPercent { hundredths }))
                                @if machine.drops_warning() {
                                    br; strong.status-down { (ui.t(Text::SecurityDropsWarning)) }
                                }
                                @if machine.more > 0 || machine.refused > 0 {
                                    br; span.hint { (ui.t(Text::SecuritySkipped { more: machine.more, refused: machine.refused })) }
                                }
                            }
                            td {
                                @match machine.rules_loaded {
                                    Some(rules) => { (rules) }
                                    None => { span.hint { (ui.t(Text::SecurityNotSaid)) } }
                                }
                            }
                            td {
                                @match machine.rules_age {
                                    Some(age) => {
                                        (ui.t(Text::SecurityRulesAge { days: age / (24 * 60 * 60) }))
                                        @if machine.rules_warning() {
                                            br; strong.status-down { (ui.t(Text::SecurityRulesWarning)) }
                                        }
                                    }
                                    None => { span.hint { (ui.t(Text::SecurityNotSaid)) } }
                                }
                            }
                            td { (when(ui, machine.at)) }
                        }
                    }
                }
            }
        }
    }
}

/// A share in hundredths of a percent, for the words.
fn hundredths(percent: f64) -> i64 {
    let scaled = (percent * 100.0).round();
    if scaled.is_finite() {
        #[allow(clippy::cast_possible_truncation)]
        let whole = scaled.clamp(0.0, 10_000.0) as i64;
        whole
    } else {
        0
    }
}

fn recent_table(ui: &Ui, recent: &[security::Recent], names: &HashMap<String, Named>) -> Markup {
    html! {
        @if recent.is_empty() {
            p.hint { (ui.t(Text::SecurityNoAlerts)) }
        } @else {
            p.hint { (ui.t(Text::SecurityRecentHint)) }
            div.table-wrap tabindex="0" role="region" aria-label=(ui.t(Text::SecurityViewRecent)) {
                table {
                    thead { tr {
                        th scope="col" { (ui.t(Text::SecurityColLastSeen)) }
                        th scope="col" { (ui.t(Text::SecurityColRule)) }
                        th scope="col" { (ui.t(Text::SecurityColSeverity)) }
                        th scope="col" { (ui.t(Text::SecurityColFrom)) }
                        th scope="col" { (ui.t(Text::SecurityColTo)) }
                        th scope="col" { (ui.t(Text::SecurityColMachine)) }
                        th scope="col" { (ui.t(Text::SecurityColTimes)) }
                    } }
                    tbody {
                        @for alert in recent {
                            tr {
                                td { (when(ui, alert.last_at)) }
                                th scope="row" {
                                    (alert.signature)
                                    br;
                                    span.hint {
                                        (ui.t(Text::SecurityRuleNumber)) (' ') (alert.signature_id)
                                        @if !alert.category.is_empty() { (' ') ("·") (' ') (alert.category) }
                                        @if !alert.proto.is_empty() { (' ') ("·") (' ') (alert.proto) }
                                        @if alert.anomaly { (' ') ("·") (' ') (ui.t(Text::SecurityAnomaly)) }
                                        @if alert.while_away { (' ') ("·") (' ') (ui.t(Text::SecurityWhileAway)) }
                                    }
                                }
                                td { (ui.t(severity_text(alert.severity))) }
                                td { (address(ui, alert.src_ip.as_deref(), alert.src_port, names)) }
                                td { (address(ui, alert.dest_ip.as_deref(), alert.dest_port, names)) }
                                td { (alert.machine) }
                                td {
                                    (alert.times)
                                    @if alert.times > 1 {
                                        br; span.hint { (ui.t(Text::SecurityFirstSeen)) (' ') (when(ui, alert.first_at)) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn rule_table(ui: &Ui, rules: &[security::ByRule]) -> Markup {
    html! {
        @if rules.is_empty() {
            p.hint { (ui.t(Text::SecurityNoAlerts)) }
        } @else {
            div.table-wrap tabindex="0" role="region" aria-label=(ui.t(Text::SecurityViewRule)) {
                table {
                    thead { tr {
                        th scope="col" { (ui.t(Text::SecurityColRule)) }
                        th scope="col" { (ui.t(Text::SecurityColSeverity)) }
                        th scope="col" { (ui.t(Text::SecurityColTimes)) }
                        th scope="col" { (ui.t(Text::SecurityColLastSeen)) }
                        th scope="col" { (ui.t(Text::SecurityColMute)) }
                    } }
                    tbody {
                        @for rule in rules {
                            tr {
                                th scope="row" {
                                    (rule.signature) br;
                                    span.hint { (ui.t(Text::SecurityRuleNumber)) (' ') (rule.signature_id) }
                                }
                                td { (ui.t(severity_text(rule.severity))) }
                                td { (rule.times) }
                                td { (when(ui, rule.last_at)) }
                                td {
                                    a href=(mute_rule_link(rule)) {
                                        (ui.t(Text::SecurityMuteLink))
                                        (screen_reader_context(ui, Text::ForName, &rule.signature))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The mute form for a rule; an anomaly (rule 0) goes by its name.
fn mute_rule_link(rule: &security::ByRule) -> String {
    if rule.signature_id == 0 {
        [
            ADMIN_SECURITY_MUTE,
            "?rule=0&name=",
            &crate::web::form::percent_encode(&rule.signature),
        ]
        .concat()
    } else {
        [
            ADMIN_SECURITY_MUTE,
            "?rule=",
            &rule.signature_id.to_string(),
        ]
        .concat()
    }
}

fn device_table(ui: &Ui, devices: &[security::ByDevice], names: &HashMap<String, Named>) -> Markup {
    html! {
        @if devices.is_empty() {
            p.hint { (ui.t(Text::SecurityNoAlerts)) }
        } @else {
            p.hint { (ui.t(Text::SecurityDeviceHint)) }
            div.table-wrap tabindex="0" role="region" aria-label=(ui.t(Text::SecurityViewDevice)) {
                table {
                    thead { tr {
                        th scope="col" { (ui.t(Text::SecurityColDevice)) }
                        th scope="col" { (ui.t(Text::SecurityColRuleCount)) }
                        th scope="col" { (ui.t(Text::SecurityColTimes)) }
                        th scope="col" { (ui.t(Text::SecurityColLastSeen)) }
                        th scope="col" { (ui.t(Text::SecurityColMute)) }
                    } }
                    tbody {
                        @for device in devices {
                            tr {
                                th scope="row" { (address(ui, device.src_ip.as_deref(), None, names)) }
                                td { (device.rules) }
                                td { (device.times) }
                                td { (when(ui, device.last_at)) }
                                td {
                                    @if let Some(ip) = &device.src_ip {
                                        a href=([ADMIN_SECURITY_MUTE, "?address=", &crate::web::form::percent_encode(ip)].concat()) {
                                            (ui.t(Text::SecurityMuteLink))
                                            (screen_reader_context(ui, Text::ForName, ip))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What a mute is for, checked: its kind, target and what the page calls
/// it (from Bottleship's own records, never from the form).
struct Target {
    what: MuteWhat,
    target: String,
    label: String,
}

/// Reads `rule=N`, `address=IP` or `what`+`target` into a [`Target`].
fn target_of(
    db: &rusqlite::Connection,
    what: &str,
    target: &str,
) -> rusqlite::Result<Option<Target>> {
    match MuteWhat::parse(what) {
        Some(MuteWhat::Rule) => {
            // An anomaly (rule 0) by its name.
            if let Some(name) = target.strip_prefix(security::ANOMALY_PREFIX) {
                let name = security::clean_reason(name);
                if name.is_empty() {
                    return Ok(None);
                }
                let key = security::rule_key(0, &name);
                let label = key
                    .strip_prefix(security::ANOMALY_PREFIX)
                    .unwrap_or(&name)
                    .to_string();
                return Ok(Some(Target {
                    what: MuteWhat::Rule,
                    target: key,
                    label,
                }));
            }
            let Ok(id) = target.parse::<i64>() else {
                return Ok(None);
            };
            if id <= 0 {
                return Ok(None);
            }
            let label = security::rule_name(db, id)?.unwrap_or_else(|| id.to_string());
            Ok(Some(Target {
                what: MuteWhat::Rule,
                target: id.to_string(),
                label,
            }))
        }
        Some(asked @ (MuteWhat::Device | MuteWhat::Address)) => {
            let names = security::names(db)?;
            // An address first: `mac()` would read 185.220.101.123 as
            // hardware address 18:52:20:10:11:23 (review of 50b).
            let Ok(ip) = target.trim().parse::<std::net::IpAddr>() else {
                // A hardware address only when a device was asked for.
                let mac = (asked == MuteWhat::Device)
                    .then(|| crate::integrations::devices::mac(target))
                    .flatten();
                let Some(mac) = mac else {
                    return Ok(None);
                };
                let label = names
                    .values()
                    .find(|named| named.mac == mac)
                    .and_then(|named| named.name.clone())
                    .unwrap_or_else(|| mac.clone());
                return Ok(Some(Target {
                    what: MuteWhat::Device,
                    target: mac,
                    label,
                }));
            };
            let ip = ip.to_string();
            // An address the network map knows is muted as its device.
            Ok(Some(match names.get(&ip) {
                Some(named) => Target {
                    what: MuteWhat::Device,
                    target: named.mac.clone(),
                    label: named.name.clone().unwrap_or_else(|| ip.clone()),
                },
                None => Target {
                    what: MuteWhat::Address,
                    target: ip.clone(),
                    label: ip,
                },
            }))
        }
        None => Ok(None),
    }
}

/// `GET /admin/security/mute?rule=N` or `?address=IP`.
pub async fn mute_form(_who: TwoStepAdminSession, context: Context) -> Response {
    if let Some(refused) = super::admin_features::off(&context, |on| on.security).await {
        return refused;
    }
    let (what, target) = match (context.query.get("rule"), context.query.get("address")) {
        // Anomalies are all rule 0: by name.
        (Some("0"), _) => (
            "rule",
            [
                security::ANOMALY_PREFIX,
                context.query.get("name").unwrap_or(""),
            ]
            .concat(),
        ),
        (Some(rule), _) => ("rule", rule.to_string()),
        (None, Some(address)) => ("address", address.to_string()),
        (None, None) => return redirect(ADMIN_SECURITY),
    };
    render_mute(&context, what, &target, &[], "", MuteFor::Day).await
}

async fn render_mute(
    context: &Context,
    what: &'static str,
    target: &str,
    problems: &[Problem],
    reason: &str,
    length: MuteFor,
) -> Response {
    let asked = target.to_string();
    let found = context
        .state
        .db
        .read(move |db| target_of(db, what, &asked))
        .await;
    let target = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => return redirect(ADMIN_SECURITY),
        Ok(Some(target)) => target,
    };
    let ui = Ui::current();
    let lengths: Vec<Choice> = MuteFor::ALL
        .into_iter()
        .map(|length| Choice {
            value: length.key(),
            label: match length {
                MuteFor::Day => Text::SecurityMuteDay,
                MuteFor::Week => Text::SecurityMuteWeek,
                MuteFor::Good => Text::SecurityMuteGood,
            },
        })
        .collect();
    let what_word = match target.what {
        MuteWhat::Rule => Text::SecurityMuteRuleWord,
        MuteWhat::Device | MuteWhat::Address => Text::SecurityMuteDeviceWord,
    };
    let main = html! {
        (problem_list(&ui, problems))
        h1 { (ui.t(Text::SecurityMuteTitle)) }
        p { a href=(ADMIN_SECURITY) { (ui.t(Text::SecurityBack)) } }
        p { (ui.t(what_word)) (' ') strong { (target.label) } (' ') code { (target.target) } }
        p { (ui.t(Text::SecurityMuteIntro)) }
        form method="post" action=(ADMIN_SECURITY_MUTE) novalidate {
            (hidden_field("what", target.what.key()))
            (hidden_field("target", &target.target))
            (choices(&ui, "length", Text::SecurityMuteLengthLegend, &lengths, length.key()))
            (text_field(&ui, &TextField {
                name: "reason",
                label: Text::SecurityReasonLabel,
                hint: Some(Text::SecurityReasonHint),
                value: reason,
                problem: problem_for(problems, "reason"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (submit_button(&ui, Text::SecurityMuteButton))
        }
    };
    page(&ui, Text::SecurityMuteTitle, !problems.is_empty(), main)
}

/// The activity log gets the full words; the Admin's alert, when a
/// Co-Admin did it, only `action` (no rule, device, address or reason).
fn log(
    db: &rusqlite::Connection,
    admin: &AdminSession,
    at: i64,
    from: std::net::IpAddr,
    words: &str,
    action: &str,
) -> rusqlite::Result<()> {
    record_admin_change(
        db,
        at,
        admin,
        Event::SettingChanged,
        security::LOG_SUBJECT,
        Some(("", words)),
        from,
    )?;
    // The rank rule: Co-Admins run the site too, and the Admin is told.
    crate::auth::tell_admin(db, admin.account_id(), at, |co_admin| {
        security::co_admin_words(co_admin, action)
    })?;
    Ok(())
}

/// `POST /admin/security/mute`. Two-factor, like where alerts go (#638).
pub async fn mute(who: TwoStepAdminSession, posted: Posted) -> Response {
    let who = who.as_admin();
    let Posted { context, answers } = posted;
    if let Some(refused) = super::admin_features::off(&context, |on| on.security).await {
        return refused;
    }
    let what: &'static str = match MuteWhat::parse(answer(&answers, "what")) {
        Some(what) => what.key(),
        None => return redirect(ADMIN_SECURITY),
    };
    let target = answer(&answers, "target").to_string();
    let chosen = MuteFor::parse(answer(&answers, "length"));
    let length = chosen.unwrap_or(MuteFor::Day);
    let typed = answer(&answers, "reason").to_string();
    let reason = security::clean_reason(&typed);
    let mut problems = Vec::new();
    if chosen.is_none() {
        problems.push(Problem {
            field: "length-day",
            text: Text::SecurityMuteLengthMissing,
        });
    }
    if reason.is_empty() {
        problems.push(Problem {
            field: "reason",
            text: Text::SecurityReasonMissing,
        });
    } else if reason.chars().count() > security::MAX_REASON_CHARS {
        problems.push(Problem {
            field: "reason",
            text: Text::SecurityReasonTooLong,
        });
    }
    if !problems.is_empty() {
        return render_mute(&context, what, &target, &problems, &typed, length).await;
    }
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let Some(found) = target_of(&db, what, &target)? else {
                return Ok(false);
            };
            let saved = security::mute(
                &db,
                found.what,
                &found.target,
                &found.label,
                length,
                &reason,
                at,
            )?;
            if saved {
                let words =
                    security::mute_log(found.what, &found.label, &found.target, length, &reason);
                let action = security::mute_action(found.what, length);
                log(&db, &who, at, from, &words, &action)?;
            }
            db.commit()?;
            Ok(saved)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(true) => redirect(&[ADMIN_SECURITY, "?notice=muted"].concat()),
        Ok(false) => redirect(ADMIN_SECURITY),
    }
}

/// `POST /admin/security/unmute`.
pub async fn unmute(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if let Some(refused) = super::admin_features::off(&context, |on| on.security).await {
        return refused;
    }
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_SECURITY);
    };
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let gone = security::unmute(&db, id, at)?;
            if let Some(gone) = &gone {
                let action = security::unmute_action(gone.what);
                log(&db, &who, at, from, &security::unmute_log(gone), action)?;
            }
            db.commit()?;
            Ok(gone.is_some())
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(true) => redirect(&[ADMIN_SECURITY, "?notice=unmuted"].concat()),
        // Nothing was muted by that number: nothing to say.
        Ok(false) => redirect(ADMIN_SECURITY),
    }
}

/// `POST /admin/security/floor`. Two-factor, like where alerts go (#638).
pub async fn save_floor(who: TwoStepAdminSession, posted: Posted) -> Response {
    let who = who.as_admin();
    let Posted { context, answers } = posted;
    if let Some(refused) = super::admin_features::off(&context, |on| on.security).await {
        return refused;
    }
    let Some(floor) = Floor::parse(answer(&answers, "floor")) else {
        return redirect(ADMIN_SECURITY);
    };
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            if security::floor(&db)? != floor {
                security::set_floor(&db, floor)?;
                log(
                    &db,
                    &who,
                    at,
                    from,
                    &security::floor_log(floor),
                    &security::floor_action(floor),
                )?;
            }
            db.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_SECURITY, "?notice=floor"].concat()),
    }
}
