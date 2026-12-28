//! Settings → Uptime and the status page (step 40, `f66` and `f38`).

use axum::response::Response;
use maud::{Markup, html};
use rusqlite::OptionalExtension;

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::features::Features;
use crate::uptime::{self, Monitor};
use crate::web::clock::Moment;
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_MONITOR, ADMIN_MONITOR_ITEM, ADMIN_STATUS_HEARTBEAT, ADMIN_UPTIME, ADMIN_UPTIME_CHECK,
    ADMIN_UPTIME_CHECK_ADD, ADMIN_UPTIME_CHECK_LOGIN, ADMIN_UPTIME_CHECK_REMOVE,
    ADMIN_UPTIME_HEARTBEAT_MAKE, ADMIN_UPTIME_HEARTBEAT_REMOVE, ADMIN_UPTIME_METRICS_MAKE,
    ADMIN_UPTIME_METRICS_REMOVE, ADMIN_UPTIME_NEW, ADMIN_UPTIME_SAVE, ADMIN_UPTIME_STATUS,
    ADMIN_UPTIME_STATUS_INCIDENT, STATUS, answer, redirect, server_error, sign_in_then,
};
use crate::web::text::Text;
use crate::web::ui::{
    NoticeKind, Ui, hidden_field, notice, notice_with, page, page_titled, secondary_button,
    submit_button,
};
use crate::web::{Context, Posted, now};

/// Status page settings, in the settings table.
const STATUS_ON: &str = "status_on";
const STATUS_ACCESS: &str = "status_access";
const STATUS_MESSAGE: &str = "status_message";
const MESSAGE_MAX: usize = 2000;
// The incident posted on the status page (Status, 0.0.5): one at a time.
const INCIDENT_TITLE: &str = "status_incident_title";
const INCIDENT_BODY: &str = "status_incident_body";
const INCIDENT_STYLE: &str = "status_incident_style";
const INCIDENT_AT: &str = "status_incident_at";
const INCIDENT_TITLE_MAX: usize = 120;
/// Planned maintenance shows on the status page this long before it starts.
const MAINTENANCE_AHEAD: i64 = 7 * 24 * 60 * 60;

/// How serious a posted incident is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IncidentStyle {
    Info,
    Warning,
    Problem,
}

impl IncidentStyle {
    fn parse(word: &str) -> Self {
        match word {
            "warning" => IncidentStyle::Warning,
            "problem" => IncidentStyle::Problem,
            _ => IncidentStyle::Info,
        }
    }

    fn word(self) -> &'static str {
        match self {
            IncidentStyle::Info => "info",
            IncidentStyle::Warning => "warning",
            IncidentStyle::Problem => "problem",
        }
    }

    fn text(self) -> Text {
        match self {
            IncidentStyle::Info => Text::StatusIncidentInfo,
            IncidentStyle::Warning => Text::StatusAlertWarning,
            IncidentStyle::Problem => Text::StatusAlertProblem,
        }
    }

    fn state(self) -> crate::web::pieces::chips::State {
        use crate::web::pieces::chips::State;
        match self {
            IncidentStyle::Info => State::Unknown,
            IncidentStyle::Warning => State::Warning,
            IncidentStyle::Problem => State::Problem,
        }
    }
}

/// The incident an admin posted, while it is up.
#[derive(Debug, Clone)]
struct PostedIncident {
    title: String,
    body: String,
    style: IncidentStyle,
    at: i64,
}

#[derive(Debug, Clone, Default)]
struct StatusSettings {
    on: bool,
    signed_in_only: bool,
    message: String,
    incident: Option<PostedIncident>,
}

fn read_setting(db: &rusqlite::Connection, key: &str) -> rusqlite::Result<Option<String>> {
    db.prepare(uptime::SETTING_QUERY)?
        .query_row([key], |row| row.get(0))
        .optional()
}

/// Whether there is a status page at all: with "Nobody" its address answers
/// "not found", so nothing links to it.
pub(crate) fn status_page_on(db: &rusqlite::Connection) -> rusqlite::Result<bool> {
    Ok(read_setting(db, STATUS_ON)?.as_deref() == Some("1"))
}

fn status_settings(db: &rusqlite::Connection) -> rusqlite::Result<StatusSettings> {
    Ok(StatusSettings {
        on: read_setting(db, STATUS_ON)?.as_deref() == Some("1"),
        signed_in_only: read_setting(db, STATUS_ACCESS)?.as_deref() == Some("signed_in"),
        message: read_setting(db, STATUS_MESSAGE)?.unwrap_or_default(),
        incident: match read_setting(db, INCIDENT_TITLE)? {
            Some(title) if !title.is_empty() => Some(PostedIncident {
                title,
                body: read_setting(db, INCIDENT_BODY)?.unwrap_or_default(),
                style: IncidentStyle::parse(&read_setting(db, INCIDENT_STYLE)?.unwrap_or_default()),
                at: read_setting(db, INCIDENT_AT)?
                    .and_then(|at| at.parse().ok())
                    .unwrap_or_default(),
            }),
            _ => None,
        },
    })
}

/// The posted incident, as the status page and its settings show it.
fn incident_card(ui: &Ui, incident: &PostedIncident) -> Markup {
    let when = Moment::in_zone(incident.at, &ui.time_zone);
    html! {
        section.status-incident.(["status-incident-", incident.style.word()].concat()) aria-labelledby="status-incident" {
            p { (crate::web::pieces::chips::state(incident.style.state(), &ui.t(incident.style.text()))) }
            h2 #status-incident { (incident.title) }
            p.status-scope { (ui.t(Text::StatusIncidentPosted)) (' ') time datetime=(when.machine) { (when.shown) } }
            @if !incident.body.trim().is_empty() {
                div.status-message { (super::site_pages::draw_message(&incident.body)) }
            }
        }
    }
}

/// One planned maintenance on the status page: whether it is on now, its
/// start and end (none for a weekly time), and the checks' shown names.
type PublicMaintenance = (bool, Option<i64>, Option<i64>, Vec<String>);

/// Planned maintenance for the status page: on now, or a one-off time that
/// starts within a week, and only for checks on the page. Never the
/// window's own name (written for admins), only its times and the names
/// the page already shows.
fn public_maintenance(
    db: &rusqlite::Connection,
    listed: &[Monitor],
    now: i64,
) -> rusqlite::Result<Vec<PublicMaintenance>> {
    let zone = uptime::maintenance::site_zone(db)?;
    let members = uptime::groups::memberships(db)?;
    let mut found = Vec::new();
    for window in uptime::maintenance::list(db)? {
        let on = uptime::maintenance::is_on(&window, now, &zone);
        let soon = !window.weekly
            && window
                .starts_at
                .is_some_and(|start| start > now && start - now <= MAINTENANCE_AHEAD);
        if !on && !soon {
            continue;
        }
        let (addresses, groups) = uptime::maintenance::targets(db, window.id)?;
        let groups = uptime::groups::covered(db, &groups)?;
        let names: Vec<String> = listed
            .iter()
            .filter(|monitor| {
                addresses.contains(&monitor.address)
                    || members
                        .get(&monitor.address)
                        .and_then(|member| member.group)
                        .is_some_and(|group| groups.contains(&group))
            })
            .map(|monitor| monitor.name.clone())
            .collect();
        if names.is_empty() {
            continue;
        }
        let (starts, ends) = if window.weekly {
            (None, None)
        } else {
            (window.starts_at, window.ends_at)
        };
        found.push((on, starts, ends, names));
    }
    Ok(found)
}

fn percent(share: Option<f64>) -> String {
    share.map_or_else(
        || "–".to_string(),
        |share| uptime::percent_text((share * 10_000.0).round() as i64, 10_000),
    )
}

pub(crate) fn percent_of((ups, checks): (i64, i64)) -> String {
    uptime::percent_text(ups, checks)
}

/// "?", said in words to a screen reader.
pub(crate) fn not_checked(ui: &Ui) -> Markup {
    html! {
        span aria-hidden="true" { (ui.t(Text::NotCheckedMark)) }
        span.visually-hidden { (ui.t(Text::StatusUnknown)) }
    }
}

/// A light, said in words too.
pub(crate) fn light(ui: &Ui, up: Option<bool>) -> Markup {
    let (class, words) = match up {
        Some(true) => ("status-up", Text::UptimeUp),
        Some(false) => ("status-down", Text::UptimeDown),
        None => {
            return html! {
                span.status-light.status-unknown title=(ui.t(Text::StatusUnknown)) { (not_checked(ui)) }
            };
        }
    };
    html! { span.status-light.(class) { (ui.t(words)) } }
}

/// A check's light, or "Maintenance" while one of its maintenance times is on.
pub(crate) fn monitor_light(ui: &Ui, monitor: &Monitor) -> Markup {
    if monitor.maintenance {
        html! { span.status-light.status-maintenance { (ui.t(Text::UptimeMaintenance)) } }
    } else {
        light(ui, monitor.up)
    }
}

/// The 90-day strip: each day a box, its share said for screen readers.
pub(crate) fn strip(ui: &Ui, days: &[Option<f64>]) -> Markup {
    html! {
        ol.uptime-strip aria-label=(ui.t(Text::UptimeStripLabel)) {
            @for day in days {
                @let class = match day {
                    None => "day-none",
                    Some(share) if *share >= 0.99 => "day-good",
                    Some(share) if *share >= 0.9 => "day-some",
                    Some(_) => "day-bad",
                };
                li.(class) { span.visually-hidden { (percent(*day)) } }
            }
        }
    }
}

/// One check as the status page and a page's status line show it: its name,
/// its light in words, its 30-day uptime and its 90-day strip. Never its
/// address, timings or errors. `heading` is the heading level (2 or 3).
pub(crate) fn status_row(ui: &Ui, monitor: &Monitor, heading: u8) -> Markup {
    let title = html! { (monitor_light(ui, monitor)) (' ') (monitor.name) };
    html! {
        section.uptime-monitor {
            @if heading == 2 { h2 { (title) } } @else { h3 { (title) } }
            p { (ui.t(Text::UptimeMonthWord)) (' ') (percent_of(monitor.month_counts)) }
            (strip(ui, &monitor.days))
        }
    }
}

/// The rows (or, for an admin, the notices) for the status lines of a
/// page's text, by [`super::collection_blocks::status_key`]. Read once per
/// page draw, and only when the page has a status line. Called only by the
/// page drawing in `site_pages`: messages and plugins never reach it.
pub(crate) async fn snippet_rows(
    state: &crate::web::AppState,
    ui: &Ui,
    body: &str,
    is_admin: bool,
) -> super::collection_blocks::Drawn {
    let mut drawn = super::collection_blocks::Drawn::new();
    let keys = crate::content::body::status_names(body);
    if keys.is_empty() {
        return drawn;
    }
    let (asked, at) = (keys.clone(), now());
    let found = match state.db.read(move |db| uptime::named(db, &asked, at)).await {
        Ok(found) => found,
        Err(error) => {
            crate::web::log_problem(&error);
            return drawn;
        }
    };
    for key in keys {
        let same: Vec<&uptime::Named> = found
            .iter()
            .filter(|one| crate::content::body::status_key(&one.monitor.name) == key)
            .collect();
        // What the admin typed first, for the notice.
        let typed = crate::content::body::status_typed(body, &key);
        // Only checks that are being checked can make a name ambiguous.
        let live: Vec<&&uptime::Named> = same
            .iter()
            .filter(|one| !one.monitor.skip && !one.gone)
            .collect();
        let tell =
            |text: Text| is_admin.then(|| notice_with(ui, NoticeKind::Important, text, &typed));
        let drawing = match (live.as_slice(), same.is_empty()) {
            ([one], _) => Some(status_row(ui, &one.monitor, 3)),
            ([], true) => tell(Text::StatusSnippetNone),
            ([], false) => tell(Text::StatusSnippetGone),
            _ => tell(Text::StatusSnippetMany),
        };
        if let Some(markup) = drawing {
            drawn.insert(super::collection_blocks::status_key(&key), markup);
        }
    }
    drawn
}

/// `GET /admin/uptime`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("saved") => Some((NoticeKind::Done, Text::UptimeSavedNotice)),
        Some("heartbeat-removed") => Some((NoticeKind::Done, Text::HeartbeatRemovedNotice)),
        Some("heartbeat-refused") => Some((NoticeKind::Important, Text::HeartbeatRefusedNotice)),
        Some("metrics-removed") => Some((NoticeKind::Done, Text::MetricsRemovedNotice)),
        Some("metrics-refused") => Some((NoticeKind::Important, Text::MetricsRefusedNotice)),
        Some("check-added") => Some((NoticeKind::Done, Text::PortCheckAddedNotice)),
        Some("check-removed") => Some((NoticeKind::Done, Text::PortCheckRemovedNotice)),
        Some("check-refused") => Some((NoticeKind::Important, Text::PortCheckRefusedNotice)),
        Some("health-refused") => Some((NoticeKind::Important, Text::UptimeHealthRefusedNotice)),
        Some("timing-refused") => Some((NoticeKind::Important, Text::UptimeTimingRefusedNotice)),
        _ => None,
    };
    draw(&context, message, None, None).await
}

/// The Uptime page; `made` is a heartbeat just made, with its secret, shown
/// this once.
async fn draw(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    made: Option<(String, String)>,
    scrape_made: Option<(String, String)>,
) -> Response {
    let at = now();
    let metrics_on = match Features::load(&context.state.db).await {
        Ok(on) => on.metrics,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let found = context
        .state
        .db
        .read(move |db| {
            Ok((
                every_check(db, at)?,
                uptime::heartbeats::list(db)?,
                if metrics_on {
                    crate::own_metrics::list(db)?
                } else {
                    Vec::new()
                },
                uptime::timing::all(db)?,
            ))
        })
        .await;
    let (monitors, beats, scrapers, timings) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let filter = Filter::from_query(&context.query);
    // Down (or about to be) first: what needs looking at, then by name.
    let mut shown: Vec<&Monitor> = monitors
        .iter()
        .filter(|monitor| filter.keeps(monitor))
        .collect();
    shown.sort_by_key(|monitor| !(monitor.up == Some(false) || monitor.pending));
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::UptimeTitle), crate::web::ui::PageHead::lead(ui.t(Text::UptimeIntro)).more(ui.t(Text::UptimeIntroMore))))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if let Some((name, secret)) = &made {
            @let path = uptime::heartbeats::PATH.replace("{secret}", secret);
            div.notice.notice-important role="status" {
                h2 { (ui.t(Text::HeartbeatMadeHeading)) (' ') (name) }
                p { (ui.t(Text::HeartbeatShownOnce)) }
                p { code { (path) } }
                p { (ui.t(Text::HeartbeatUseHint)) }
                pre { code { (ui.t(Text::HeartbeatCurlExample)) (path) } }
            }
        }
        // The one thing most visits come for, first (design critique 2026-11-28).
        p.page-actions {
            a.button href=(ADMIN_UPTIME_NEW) { (ui.t(Text::UptimeAddCheckButton)) }
            (' ')
            a.button.button-secondary href=(ADMIN_UPTIME_STATUS) { (ui.t(Text::StatusSettingsHeading)) }
            (' ')
            a href=(ADMIN_MONITOR) { (ui.t(Text::UptimeOpenMonitorLink)) }
        }
        (crate::web::ui::section(&ui, "checks", Text::UptimeChecksHeading, None, html! {
            @if monitors.is_empty() {
                (crate::web::ui::empty_state(&ui, Text::UptimeNone, Text::UptimeNoneHow, Some(ADMIN_UPTIME_NEW)))
                (crate::web::ui::import_link(crate::imports::words::LINK_CHECKS, crate::web::pages::common::ADMIN_UPTIME_IMPORT))
            } @else {
                (filter_bar(&ui, &filter))
                @if shown.is_empty() {
                    p { (ui.t(Text::UptimeNoneMatch)) }
                } @else {
                    div.table-wrap tabindex="0" role="region" aria-label=(ui.t(Text::UptimeChecksHeading)) {
                        table.uptime-list {
                            thead { tr {
                                th scope="col" { (ui.t(Text::UptimeColCheck)) }
                                th scope="col" { (ui.t(Text::UptimeColKind)) }
                                th scope="col" { (ui.t(Text::UptimeColEvery)) }
                                th scope="col" { (ui.t(Text::UptimeColStatusPage)) }
                                th scope="col" { span.visually-hidden { (ui.t(Text::UptimeColChange)) } }
                            } }
                            tbody {
                                @for monitor in &shown {
                                    @let every = timings.get(&monitor.address).map_or(uptime::timing::Timing::default().every_minutes, |seen| seen.timing.every_minutes);
                                    @let link = check_link(&monitor.address);
                                    tr {
                                        th scope="row" {
                                            (monitor_light(&ui, monitor)) (' ')
                                            a href=(link) { bdi { (monitor.name) } }
                                            br;
                                            small { code { (monitor.address) } }
                                        }
                                        td { (ui.t(kind_of(monitor).text())) }
                                        td {
                                            @if monitor.skip { (ui.t(Text::UptimeNotChecked)) }
                                            @else { (uptime::duration_words(every * 60)) }
                                        }
                                        td { (ui.t(if monitor.on_status { Text::UptimeShownWord } else { Text::UptimeNotShownWord })) }
                                        td { a href=(link) { (ui.t(Text::UptimeChangeLink)) (screen_reader_name(&monitor.name)) } }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }))
        (heartbeats_section(&ui, &beats))
        @if metrics_on {
            (metrics_section(&ui, &scrapers, scrape_made.as_ref()))
        }
    };
    page(&ui, Text::UptimeTitle, false, main)
}

/// Status's TCP, DNS and ping checks (step 49e): the form to add one.
/// A TCP check filled in from the network page's "Add an uptime check"
/// (#74): an address, a port and a name, each checked; anything else is left
/// empty. Saving checks everything again.
#[derive(Default)]
pub(crate) struct CheckPrefill {
    name: String,
    host: String,
    port: String,
}

impl CheckPrefill {
    fn from_query(query: &crate::web::form::FormAnswers) -> Self {
        let host = query
            .get("host")
            .and_then(|host| host.parse::<std::net::IpAddr>().ok())
            .map(|ip| ip.to_string())
            .unwrap_or_default();
        let port = query
            .get("port")
            .and_then(|port| port.parse::<u16>().ok())
            .filter(|port| *port > 0)
            .map(|port| port.to_string())
            .unwrap_or_default();
        let name = query
            .get("name")
            .filter(|name| {
                name.chars().count() <= uptime::probes::MOST_NAME_CHARS
                    && !name.chars().any(char::is_control)
            })
            .unwrap_or_default()
            .to_string();
        Self { name, host, port }
    }
}

fn port_check_form(ui: &Ui, prefill: &CheckPrefill, kind: &str) -> Markup {
    html! {
                    form method="post" action=(ADMIN_UPTIME_CHECK_ADD) {
                    div.field {
                        label.label for="check-name" { (ui.t(Text::PortCheckNameLabel)) }
                        input.text-input type="text" #check-name name="name" required maxlength=(uptime::probes::MOST_NAME_CHARS) value=(prefill.name);
                    }
                    (hidden_field("kind", kind))
                    div.field {
                        label.label for="check-host" { (ui.t(Text::PortCheckHostLabel)) }
                        p.hint #check-host-hint { (ui.t(Text::PortCheckHostHint)) }
                        input.text-input type="text" #check-host name="host" required maxlength="253" aria-describedby="check-host-hint" value=(prefill.host);
                    }
                    @if kind != "ping" {
                    div.field {
                        label.label for="check-port" { (ui.t(Text::PortCheckPortLabel)) }
                        p.hint #check-port-hint { (ui.t(if uptime::probes::DbKind::from_key(kind).is_some() { Text::DbCheckPortHint } else { Text::PortCheckPortHint })) }
                        input.text-input type="text" #check-port name="port" inputmode="numeric" pattern="[0-9]{0,5}" maxlength="5" aria-describedby="check-port-hint" value=(prefill.port);
                    }
                    }
                    @if kind == "dns" {
                    div.field {
                        label.label for="check-lookup" { (ui.t(Text::PortCheckLookupLabel)) }
                        p.hint #check-lookup-hint { (ui.t(Text::PortCheckLookupHint)) }
                        input.text-input type="text" #check-lookup name="lookup" required maxlength="253" aria-describedby="check-lookup-hint";
                    }
                    div.field {
                        label.label for="check-record" { (ui.t(Text::PortCheckRecordLabel)) }
                        select.text-input #check-record name="record" {
                            @for (record, words) in [
                                (uptime::probes::Record::A, Text::PortCheckRecordA),
                                (uptime::probes::Record::Aaaa, Text::PortCheckRecordAaaa),
                                (uptime::probes::Record::Cname, Text::PortCheckRecordCname),
                                (uptime::probes::Record::Mx, Text::PortCheckRecordMx),
                                (uptime::probes::Record::Txt, Text::PortCheckRecordTxt),
                            ] {
                                option value=(record.key()) { (ui.t(words)) }
                            }
                        }
                    }
                    div.field {
                        label.label for="check-wanted" { (ui.t(Text::PortCheckWantedLabel)) }
                        p.hint #check-wanted-hint { (ui.t(Text::PortCheckWantedHint)) }
                        input.text-input type="text" #check-wanted name="wanted" maxlength=(uptime::probes::MOST_WANTED_CHARS) aria-describedby="check-wanted-hint";
                    }
                    }
                    @if uptime::probes::DbKind::from_key(kind).is_some() {
                    div.field {
                        label.label for="check-user" { (ui.t(Text::DbCheckUserLabel)) }
                        p.hint #check-user-hint { (ui.t(if kind == "redis" { Text::DbCheckRedisUserHint } else { Text::DbCheckUserHint })) }
                        input.text-input type="text" #check-user name="user" required[kind != "redis"] maxlength=(uptime::probes::MOST_LOGIN_CHARS) autocomplete="off" spellcheck="false" aria-describedby="check-user-hint";
                    }
                    div.field {
                        label.label for="check-password" { (ui.t(Text::DbCheckPasswordLabel)) }
                        p.hint #check-password-hint { (ui.t(Text::DbCheckPasswordHint)) }
                        input.text-input type="password" #check-password name="password" maxlength=(uptime::probes::MOST_PASSWORD_BYTES) autocomplete="new-password" aria-describedby="check-password-hint";
                    }
                    div.field {
                        label.label for="check-dbname" { (ui.t(match kind { "redis" => Text::DbCheckRedisNameLabel, "mongodb" => Text::DbCheckMongoNameLabel, _ => Text::DbCheckNameLabel })) }
                        p.hint #check-dbname-hint { (ui.t(match kind { "redis" => Text::DbCheckRedisNameHint, "mongodb" => Text::DbCheckMongoNameHint, _ => Text::DbCheckNameHint })) }
                        input.text-input type="text" #check-dbname name="dbname" maxlength=(uptime::probes::MOST_LOGIN_CHARS) autocomplete="off" spellcheck="false" aria-describedby="check-dbname-hint";
                    }
                    div.field {
                        label.label for="check-secure" {
                            input type="checkbox" #check-secure name="secure" value="on" aria-describedby="check-secure-hint";
                            (' ') (ui.t(Text::DbCheckSecureLabel))
                        }
                        p.hint #check-secure-hint { (ui.t(Text::DbCheckSecureHint)) }
                    }
                    }
                    (submit_button(ui, Text::PortCheckAddButton))
                }
    }
}

/// Settings → Uptime's Prometheus section (step 49f): scrape tokens for
/// `/metrics`; `made` is one just made, shown this once.
fn metrics_section(
    ui: &Ui,
    tokens: &[crate::own_metrics::ScrapeToken],
    made: Option<&(String, String)>,
) -> Markup {
    crate::web::ui::section(
        ui,
        "metrics",
        Text::MetricsHeading,
        Some(html! { (ui.t(Text::MetricsIntro)) }),
        html! {
            @if let Some((name, secret)) = made {
                div.notice.notice-important role="status" {
                    h3 { (ui.t(Text::MetricsMadeHeading)) (' ') (name) }
                    p { (ui.t(Text::MetricsShownOnce)) }
                    p { code { (secret) } }
                }
            }
            @if tokens.is_empty() {
                (crate::web::ui::empty_state(ui, Text::MetricsNone, Text::MetricsNoneHow, None))
            }
            @for token in tokens {
                section.message.uptime-monitor {
                    h3 { (token.name) }
                    p {
                        (ui.t(Text::MetricsMadeWord)) (' ')
                        @let made_at = Moment::in_zone(token.made_at, &ui.time_zone);
                        time datetime=(made_at.machine) { (made_at.shown) }
                        (' ') ("·") (' ') (ui.t(Text::MetricsLastUsedWord)) (' ')
                        @if let Some(last) = token.last_used_at {
                            @let when = Moment::in_zone(last, &ui.time_zone);
                            time datetime=(when.machine) { (when.shown) }
                        } @else {
                            (ui.t(Text::MetricsNeverWord))
                        }
                    }
                    form method="post" action=(ADMIN_UPTIME_METRICS_REMOVE) {
                        (hidden_field("id", &token.id.to_string()))
                        (secondary_button(ui, Text::MetricsRemoveButton, Some((Text::ForName, &token.name))))
                    }
                }
            }
            (crate::web::ui::add_form(ui, Text::MetricsAddSummary, false, html! {
                    form method="post" action=(ADMIN_UPTIME_METRICS_MAKE) {
                    div.field {
                        label.label for="metrics-name" { (ui.t(Text::MetricsNameLabel)) }
                        input.text-input type="text" #metrics-name name="name" required maxlength=(crate::own_metrics::MOST_NAME_CHARS);
                    }
                    (submit_button(ui, Text::MetricsMakeButton))
                }
            }))
        },
    )
}

/// The waits offered between a job's runs, and the extra time before late.
pub(crate) const EVERY_CHOICES: [i64; 7] =
    [300, 900, 3_600, 6 * 3_600, 86_400, 7 * 86_400, 31 * 86_400];
pub(crate) const GRACE_CHOICES: [i64; 5] = [0, 300, 1_800, 3_600, 6 * 3_600];

fn how_long(seconds: i64) -> String {
    uptime::duration_words(seconds)
}

fn heartbeats_section(ui: &Ui, beats: &[uptime::heartbeats::Heartbeat]) -> Markup {
    crate::web::ui::section(
        ui,
        "heartbeats",
        Text::HeartbeatsHeading,
        Some(html! { (ui.t(Text::HeartbeatsIntro)) }),
        html! {
            @if beats.is_empty() {
                (crate::web::ui::empty_state(ui, Text::HeartbeatsNone, Text::HeartbeatsNoneHow, Some(HEARTBEAT_NEW)))
            }
            @for beat in beats {
                section.message.uptime-monitor {
                    h3 {
                        @let (class, words) = if beat.paused {
                            ("status-unknown", Text::HeartbeatPaused)
                        } else if beat.stuck {
                            ("status-down", Text::HeartbeatStuck)
                        } else if beat.late {
                            ("status-down", Text::HeartbeatLate)
                        } else if beat.last_ping_at.is_some() {
                            ("status-up", Text::HeartbeatOnTime)
                        } else {
                            ("status-unknown", Text::HeartbeatWaiting)
                        };
                        span.status-light.(class) { (ui.t(words)) }
                        (' ') (beat.name)
                    }
                    p {
                        (ui.t(Text::HeartbeatEveryWord)) (' ') @if let Some(pattern) = &beat.schedule { (pattern) (' ') ("(") (beat.zone) (")") } @else { (how_long(beat.every_seconds)) }
                        @if beat.grace_seconds > 0 {
                            (' ') ("·") (' ') (ui.t(Text::HeartbeatGraceWord)) (' ') (how_long(beat.grace_seconds))
                        }
                        (' ') ("·") (' ') (ui.t(Text::HeartbeatLastWord)) (' ')
                        @if let Some(last) = beat.last_ping_at {
                            @let when = Moment::in_zone(last, &ui.time_zone);
                            time datetime=(when.machine) { (when.shown) }
                        } @else {
                            (ui.t(Text::HeartbeatNeverWord))
                        }
                    }
                    form method="post" action=(ADMIN_UPTIME_HEARTBEAT_REMOVE) {
                        (hidden_field("id", &beat.id.to_string()))
                        (secondary_button(ui, Text::HeartbeatRemoveButton, Some((Text::ForName, &beat.name))))
                    }
                }
            }
        },
    )
}

/// The form that makes a heartbeat (on Add a check).
fn heartbeat_form(ui: &Ui) -> Markup {
    html! {
                    form method="post" action=(ADMIN_UPTIME_HEARTBEAT_MAKE) {
                    div.field {
                        label.label for="heartbeat-name" { (ui.t(Text::HeartbeatNameLabel)) }
                        input.text-input type="text" #heartbeat-name name="name" required maxlength=(uptime::heartbeats::MOST_NAME_CHARS);
                    }
                    div.field {
                        label.label for="heartbeat-every" { (ui.t(Text::HeartbeatEveryLabel)) }
                        select.text-input #heartbeat-every name="every" {
                            @for seconds in EVERY_CHOICES {
                                option value=(seconds) selected[seconds == 86_400] { (how_long(seconds)) }
                            }
                        }
                    }
                    div.field {
                        label.label for="heartbeat-grace" { (ui.t(Text::HeartbeatGraceLabel)) }
                        select.text-input #heartbeat-grace name="grace" {
                            @for seconds in GRACE_CHOICES {
                                option value=(seconds) selected[seconds == 1_800] {
                                    @if seconds == 0 { (ui.t(Text::HeartbeatGraceNone)) } @else { (how_long(seconds)) }
                                }
                            }
                        }
                    }
                    (crate::web::pages::status_heartbeats::schedule_fields(ui, "heartbeat", "", uptime::heartbeats::zone_name(&ui.time_zone)))
                    (crate::web::pages::status_heartbeats::max_run_field(ui, "heartbeat", Some(3_600)))
                    (submit_button(ui, Text::HeartbeatMakeButton))
                }

    }
}

/// A TCP or DNS check added but not yet checked: listed at once, its light
/// unknown, so it doesn't seem lost until the next round.
fn waiting(check: &uptime::probes::PortCheck) -> Monitor {
    Monitor {
        address: check.probe.address(),
        name: check.name.clone(),
        up: None,
        since: None,
        last_ms: None,
        skip: false,
        maintenance: false,
        on_status: false,
        pending: false,
        day_counts: (0, 0),
        month_counts: (0, 0),
        quarter_counts: (0, 0),
        year_counts: (0, 0),
        average_ms: None,
        days: Vec::new(),
    }
}

/// Every monitor, and the TCP and DNS checks not yet checked.
fn every_check(db: &rusqlite::Connection, at: i64) -> rusqlite::Result<Vec<Monitor>> {
    let mut all = uptime::monitors(db, at)?;
    for check in uptime::probes::list(db)? {
        let address = check.probe.address();
        if !all.iter().any(|monitor| monitor.address == address) {
            all.push(waiting(&check));
        }
    }
    Ok(all)
}

/// What a check is, for the list's Kind column and its filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckKind {
    Web,
    Port,
    NameServer,
    Ping,
    Database,
}

impl CheckKind {
    fn text(self) -> Text {
        match self {
            CheckKind::Web => Text::UptimeKindWeb,
            CheckKind::Port => Text::UptimeKindPort,
            CheckKind::NameServer => Text::UptimeKindDns,
            CheckKind::Ping => Text::UptimeKindPing,
            CheckKind::Database => Text::UptimeKindDatabase,
        }
    }
}

fn kind_of(monitor: &Monitor) -> CheckKind {
    match uptime::probes::Probe::parse(&monitor.address) {
        None => CheckKind::Web,
        Some(uptime::probes::Probe::Tcp { .. }) => CheckKind::Port,
        Some(uptime::probes::Probe::Dns { .. }) => CheckKind::NameServer,
        Some(uptime::probes::Probe::Ping { .. }) => CheckKind::Ping,
        Some(uptime::probes::Probe::Database { .. }) => CheckKind::Database,
    }
}

/// The list's search and filter, from the address (`?q=…&show=…`), so they
/// work without JavaScript and can be bookmarked.
struct Filter {
    words: String,
    show: &'static str,
}

const SHOWS: [(&str, Text); 7] = [
    ("all", Text::UptimeShowAll),
    ("down", Text::UptimeShowDown),
    ("web", Text::UptimeKindWeb),
    ("port", Text::UptimeKindPort),
    ("dns", Text::UptimeKindDns),
    ("ping", Text::UptimeKindPing),
    ("database", Text::UptimeKindDatabase),
];

impl Filter {
    fn from_query(query: &crate::web::form::FormAnswers) -> Self {
        let words = query
            .get("q")
            .unwrap_or_default()
            .trim()
            .chars()
            .take(100)
            .collect::<String>()
            .to_lowercase();
        let wanted = query.get("show").unwrap_or_default();
        let show = SHOWS
            .iter()
            .map(|(key, _)| *key)
            .find(|key| *key == wanted)
            .unwrap_or("all");
        Self { words, show }
    }

    fn keeps(&self, monitor: &Monitor) -> bool {
        let kind = kind_of(monitor);
        let shown = match self.show {
            "down" => monitor.up == Some(false) || monitor.pending,
            "web" => kind == CheckKind::Web,
            "port" => kind == CheckKind::Port,
            "dns" => kind == CheckKind::NameServer,
            "ping" => kind == CheckKind::Ping,
            "database" => kind == CheckKind::Database,
            _ => true,
        };
        shown
            && (self.words.is_empty()
                || monitor.name.to_lowercase().contains(&self.words)
                || monitor.address.to_lowercase().contains(&self.words))
    }
}

fn filter_bar(ui: &Ui, filter: &Filter) -> Markup {
    html! {
        form.uptime-filter method="get" action=(ADMIN_UPTIME) role="search" {
            div.field {
                label.label for="uptime-q" { (ui.t(Text::UptimeSearchLabel)) }
                input.text-input type="search" #uptime-q name="q" value=(filter.words) maxlength="100";
            }
            input type="hidden" name="show" value=(filter.show);
            (submit_button(ui, Text::UptimeSearchButton))
        }
        nav.uptime-shows aria-label=(ui.t(Text::UptimeShowLabel)) {
            ul {
                @for (key, words) in SHOWS {
                    li {
                        @let href = [ADMIN_UPTIME, "?show=", key, "&q=", &crate::web::form::percent_encode(&filter.words)].concat();
                        @if key == filter.show {
                            a.chip aria-current="true" href=(href) { (ui.t(words)) }
                        } @else {
                            a.chip href=(href) { (ui.t(words)) }
                        }
                    }
                }
            }
        }
    }
}

/// One check's own settings page.
pub(crate) fn check_link(address: &str) -> String {
    [
        ADMIN_UPTIME_CHECK,
        "?address=",
        &crate::web::form::percent_encode(address),
    ]
    .concat()
}

/// A database check's account and password: the account shown, the
/// password never, and an empty password box keeps the saved one.
fn login_form(ui: &Ui, id: i64, user: &str, redis: bool) -> Markup {
    crate::web::ui::section(
        ui,
        "change-login",
        Text::DbCheckChangeTitle,
        Some(html! { (ui.t(Text::DbCheckChangeHint)) }),
        html! {
            form method="post" action=(ADMIN_UPTIME_CHECK_LOGIN) {
                (hidden_field("id", &id.to_string()))
                div.field {
                    label.label for="login-user" { (ui.t(Text::DbCheckUserLabel)) }
                    input.text-input type="text" #login-user name="user" value=(user) required[!redis] maxlength=(uptime::probes::MOST_LOGIN_CHARS) autocomplete="off" spellcheck="false";
                }
                div.field {
                    label.label for="login-password" { (ui.t(Text::DbCheckNewPasswordLabel)) }
                    p.hint #login-password-hint { (ui.t(Text::DbCheckNewPasswordHint)) }
                    input.text-input type="password" #login-password name="password" maxlength=(uptime::probes::MOST_PASSWORD_BYTES) autocomplete="new-password" aria-describedby="login-password-hint";
                }
                div.choice {
                    input type="checkbox" #login-remove name="remove_password" value="on";
                    label for="login-remove" { (ui.t(Text::DbCheckRemovePasswordLabel)) }
                }
                (submit_button(ui, Text::DbCheckChangeButton))
            }
        },
    )
}

/// The check's name after "Change", for screen readers ("Change Jellyfin").
fn screen_reader_name(name: &str) -> Markup {
    html! { span.visually-hidden { (' ') (name) } }
}

/// `GET /admin/uptime/check?address=…`: one check's settings (design
/// critique 2026-11-28: one check at a time, not all of them at once).
pub async fn check_page(_who: AdminSession, context: Context) -> Response {
    let address = context.query.get("address").unwrap_or_default().to_string();
    let at = now();
    let wanted = address.clone();
    let site = Ui::chosen_site();
    let found = context
        .state
        .db
        .read(move |db| {
            let Some(monitor) = every_check(db, at)?
                .into_iter()
                .find(|monitor| monitor.address == wanted)
            else {
                return Ok(None);
            };
            let pick = |pages: Vec<(String, uptime::health::Health)>| {
                pages
                    .into_iter()
                    .find(|(address, _)| *address == wanted)
                    .map(|(_, page)| page)
            };
            let chosen = pick(uptime::health::chosen(db)?);
            let usual = pick(uptime::health::defaults(db)?);
            let timing = uptime::timing::all(db)?
                .remove(&wanted)
                .map(|seen| seen.timing)
                .unwrap_or_default();
            let port_check = uptime::probes::list(db)?
                .into_iter()
                .find(|check| check.probe.address() == wanted)
                .map(|check| {
                    // A database check also gives its account (never its password).
                    let login = check.login.as_ref().map(|login| {
                        (
                            login.user.clone(),
                            check.probe.kind()
                                == uptime::probes::Kind::Database(uptime::probes::DbKind::Redis),
                        )
                    });
                    (check.id, login)
                });
            let web_id = match crate::web::pages::uptime_actions::owner(db, &wanted)? {
                crate::web::pages::uptime_actions::Own::Web(id) => Some(id),
                _ => None,
            };
            let badge = uptime::badges::of(db, &wanted)?;
            // The dashboard app this check is for, whose address it follows.
            let app = crate::boards::apps::checked_at(db, site, &wanted)?;
            Ok::<_, rusqlite::Error>(Some((
                monitor, chosen, usual, timing, port_check, web_id, badge, app,
            )))
        })
        .await;
    let (monitor, chosen, usual, timing, port_check, web_id, badge, app) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => return crate::web::pages::not_found::missing(&context).await,
        Ok(Some(found)) => found,
    };
    let ui = Ui::current();
    let message = match context.query.get("notice") {
        Some("health-refused") => Some((NoticeKind::Important, Text::UptimeHealthRefusedNotice)),
        Some("timing-refused") => Some((NoticeKind::Important, Text::UptimeTimingRefusedNotice)),
        Some("name-refused") => Some((NoticeKind::Important, Text::UptimeNameRefusedNotice)),
        Some("login-changed") => Some((NoticeKind::Done, Text::DbCheckChangedNotice)),
        Some("login-refused") => Some((NoticeKind::Important, Text::DbCheckChangeRefusedNotice)),
        Some("address-changed") => Some((NoticeKind::Done, Text::WebCheckEditedNotice)),
        Some("address-bad") => Some((NoticeKind::Important, Text::WebCheckBadAddress)),
        Some("address-blocked") => Some((NoticeKind::Important, Text::WebCheckNotAllowed)),
        Some("address-taken") => Some((NoticeKind::Important, Text::WebCheckEditTaken)),
        Some("badge-saved") => Some((NoticeKind::Done, Text::BadgeSavedNotice)),
        Some("badge-refused") => Some((NoticeKind::Important, Text::BadgeRefusedNotice)),
        _ => None,
    };
    let badge = match badge {
        Some((code, badge)) => Some((
            crate::web::pages::uptime_badge::whole_address(&context, &code).await,
            badge,
        )),
        None => None,
    };
    let main = html! {
        p { a href=(ADMIN_UPTIME) { (ui.t(Text::UptimeBackToChecks)) } }
        h1 { (monitor_light(&ui, &monitor)) (' ') bdi { (monitor.name) } }
        p.hint { code { (monitor.address) } }
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        p { a href=([ADMIN_MONITOR_ITEM, "?address=", &crate::web::form::percent_encode(&monitor.address)].concat()) { (ui.t(Text::UptimeHistoryLink)) } }
        @if let Some(id) = web_id {
            (crate::web::pages::uptime_web::edit_form(&ui, id, &monitor.address))
        }
        (monitor_item(&ui, &monitor, chosen, usual, &timing))
        @if let Some((id, Some((user, redis)))) = &port_check {
            (login_form(&ui, *id, user, *redis))
        }
        (crate::web::pages::uptime_badge::badge_section(&ui, &monitor.address, badge.as_ref()))
        @if let Some((id, _)) = port_check {
            form method="post" action=(ADMIN_UPTIME_CHECK_REMOVE) {
                (hidden_field("id", &id.to_string()))
                (secondary_button(&ui, Text::PortCheckRemoveButton, None))
            }
        } @else {
            p.hint { (ui.t(Text::UptimeComesFromHint)) }
            @if let Some(app) = app {
                p { a href=(format!("{}?edit={app}#app-form", crate::web::pages::common::ADMIN_BOARD_APPS)) { (ui.t(Text::UptimeChangeOnApp)) } }
            }
        }
    };
    page_titled(&ui, &monitor.name, false, main)
}

/// Add a check's choices, and the address of each.
pub(crate) const HEARTBEAT_NEW: &str = "/admin/uptime/new?kind=heartbeat";

/// `GET /admin/uptime/new?kind=…`: choose what to check, then only that
/// kind's form (design critique 2026-11-28: one obvious way to add).
pub async fn new_page(_who: AdminSession, context: Context) -> Response {
    let ui = Ui::current();
    // Opens on Web page, the commonest check (#521, task 2).
    let kind = context
        .query
        .get("kind")
        .filter(|kind| !kind.is_empty())
        .unwrap_or("web");
    let message = match context.query.get("notice") {
        Some("check-refused") => Some((NoticeKind::Important, Text::PortCheckRefusedNotice)),
        Some("heartbeat-refused") => Some((NoticeKind::Important, Text::HeartbeatRefusedNotice)),
        Some("heartbeat-grace") => Some((NoticeKind::Important, Text::HeartbeatGraceNotice)),
        _ => None,
    };
    let main = new_main(
        &ui,
        kind,
        message,
        &CheckPrefill::from_query(&context.query),
        &crate::web::pages::uptime_web::WebForm {
            name: CheckPrefill::from_query(&context.query).name,
            ..Default::default()
        },
    );
    page(&ui, Text::UptimeNewTitle, false, main)
}

/// The Add a check page for `kind`: the kinds to choose from and
/// the chosen kind's form. Also what a refused or tried web page
/// check shows again.
pub(crate) fn new_main(
    ui: &Ui,
    kind: &str,
    message: Option<(NoticeKind, Text)>,
    prefill: &CheckPrefill,
    web: &crate::web::pages::uptime_web::WebForm,
) -> Markup {
    let choices = [
        ("web", Text::UptimeNewWeb, Text::UptimeNewWebHint),
        ("tcp", Text::UptimeNewPort, Text::UptimeNewPortHint),
        ("dns", Text::UptimeNewDns, Text::UptimeNewDnsHint),
        ("ping", Text::UptimeNewPing, Text::UptimeNewPingHint),
        (
            "postgres",
            Text::UptimeNewPostgres,
            Text::UptimeNewPostgresHint,
        ),
        ("mysql", Text::UptimeNewMysql, Text::UptimeNewMysqlHint),
        ("redis", Text::UptimeNewRedis, Text::UptimeNewRedisHint),
        ("mongodb", Text::UptimeNewMongo, Text::UptimeNewMongoHint),
        (
            "heartbeat",
            Text::UptimeNewHeartbeat,
            Text::UptimeNewHeartbeatHint,
        ),
    ];
    html! {
        p { a href=(ADMIN_UPTIME) { (ui.t(Text::UptimeBackToChecks)) } }
        (crate::web::ui::page_head(ui, &ui.t(Text::UptimeNewTitle), crate::web::ui::PageHead::default()))
        @if let Some((kind, text)) = message {
            (notice(ui, kind, text))
        }
        nav aria-label=(ui.t(Text::UptimeNewChooseLabel)) {
            ul.uptime-kinds {
                @for (key, words, hint) in choices {
                    li {
                        @let href = [ADMIN_UPTIME_NEW, "?kind=", key].concat();
                        a.uptime-kind href=(href) aria-current=[(key == kind).then_some("true")] {
                            strong { (ui.t(words)) }
                            span.hint { (ui.t(hint)) }
                        }
                    }
                }
            }
        }
        @match kind {
            "web" => {
                (crate::web::pages::uptime_web::form(ui, web))
            }
            "tcp" | "dns" => {
                (crate::web::ui::section(ui, "new-check", if kind == "tcp" { Text::UptimeNewPort } else { Text::UptimeNewDns }, None,
                    port_check_form(ui, prefill, kind)))
            }
            "ping" => {
                (crate::web::ui::section(ui, "new-check", Text::UptimeNewPing, None, html! {
                    @if !uptime::probes::ping_allowed() {
                        (notice(ui, NoticeKind::Important, Text::PingNotAllowed))
                    }
                    (port_check_form(ui, prefill, kind))
                }))
            }
            "postgres" | "mysql" | "redis" | "mongodb" => {
                (crate::web::ui::section(ui, "new-check", match kind { "mysql" => Text::UptimeNewMysql, "redis" => Text::UptimeNewRedis, "mongodb" => Text::UptimeNewMongo, _ => Text::UptimeNewPostgres }, None,
                    port_check_form(ui, prefill, kind)))
            }
            "heartbeat" => {
                (crate::web::ui::section(ui, "new-check", Text::UptimeNewHeartbeat, Some(html! { (ui.t(Text::HeartbeatsIntro)) }), heartbeat_form(ui)))
            }
            _ => {}
        }
    }
}

/// `GET /admin/uptime/status`: the status page's settings, on their own.
pub async fn status_settings_page(_who: AdminSession, context: Context) -> Response {
    let read = context.state.db.read(|db| {
        let listed = uptime::on_status_count(db)?;
        Ok((status_settings(db)?, listed))
    });
    let (settings, listed) = match read.await {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let saved = context.query.get("notice") == Some("saved");
    let main = html! {
        // A tab of Status (0.0.5), drawn like the other four: the main
        // layout, Status's title, this tab's words as the lead.
        (crate::web::ui::page_head(&ui, &ui.t(Text::MonitorTitle), crate::web::ui::PageHead::lead(html! { (ui.t(Text::StatusSettingsIntro)) (' ') @if settings.on { a href=(STATUS) { (STATUS) } } @else { code { (STATUS) } } })))
        (crate::web::pages::monitor::status_tabs(&ui, crate::web::pages::common::ADMIN_UPTIME_STATUS, &[]))
        // Which checks are listed is chosen on each check, so say where
        // (testbench, 2026-12-18): a page set to Everyone with nothing
        // ticked showed visitors an empty page.
        @if listed == 0 {
            (notice(&ui, NoticeKind::Important, Text::StatusNothingYet))
        }
        p.hint { (crate::web::ui::linked(&ui, Text::StatusPickChecksHint, ADMIN_UPTIME)) }
        @if saved {
            (notice(&ui, NoticeKind::Done, Text::UptimeSavedNotice))
        }
        form method="post" action=(ADMIN_UPTIME_STATUS) {
            fieldset.field {
                legend.label { (ui.t(Text::StatusShowLegend)) }
                div.choices {
                    @for (value, words, on) in [
                        ("off", Text::StatusOff, !settings.on),
                        ("everyone", Text::StatusEveryone, settings.on && !settings.signed_in_only),
                        ("signed_in", Text::StatusSignedIn, settings.on && settings.signed_in_only),
                    ] {
                        div.choice {
                            input type="radio" id=(["status-", value].concat()) name="show" value=(value) checked[on];
                            label for=(["status-", value].concat()) { (ui.t(words)) }
                        }
                    }
                }
            }
            div.field {
                label.label for="status_message" { (ui.t(Text::StatusMessageLabel)) }
                p.hint { (ui.t(Text::StatusMessageHint)) }
                textarea.text-input #status_message name="message" rows="4" maxlength=(MESSAGE_MAX) { (settings.message) }
            }
            (submit_button(&ui, Text::StatusSaveButton))
        }
        (crate::web::ui::section(&ui, "incident", Text::StatusIncidentHeading, Some(html! { (ui.t(Text::StatusIncidentIntro)) }), html! {
            @if let Some(incident) = &settings.incident {
                (incident_card(&ui, incident))
                form method="post" action=(ADMIN_UPTIME_STATUS_INCIDENT) {
                    (hidden_field("do", "resolve"))
                    (secondary_button(&ui, Text::StatusIncidentResolve, None))
                }
            }
            form method="post" action=(ADMIN_UPTIME_STATUS_INCIDENT) {
                (hidden_field("do", "post"))
                fieldset.field {
                    legend.label { (ui.t(Text::StatusIncidentStyleLabel)) }
                    div.choices {
                        @for style in [IncidentStyle::Info, IncidentStyle::Warning, IncidentStyle::Problem] {
                            @let chosen = settings.incident.as_ref().map_or(style == IncidentStyle::Info, |incident| incident.style == style);
                            div.choice {
                                input type="radio" id=(["incident-", style.word()].concat()) name="style" value=(style.word()) checked[chosen];
                                label for=(["incident-", style.word()].concat()) { (ui.t(style.text())) }
                            }
                        }
                    }
                }
                div.field {
                    label.label for="incident_title" { (ui.t(Text::StatusIncidentTitleLabel)) }
                    input.text-input #incident_title type="text" name="title" required maxlength=(INCIDENT_TITLE_MAX)
                        value=(settings.incident.as_ref().map(|incident| incident.title.as_str()).unwrap_or_default());
                }
                div.field {
                    label.label for="incident_body" { (ui.t(Text::StatusIncidentBodyLabel)) }
                    p.hint { (ui.t(Text::StatusIncidentBodyHint)) }
                    textarea.text-input #incident_body name="body" rows="4" maxlength=(MESSAGE_MAX) {
                        (settings.incident.as_ref().map(|incident| incident.body.as_str()).unwrap_or_default())
                    }
                }
                (submit_button(&ui, if settings.incident.is_some() { Text::StatusIncidentUpdate } else { Text::StatusIncidentPost }))
            }
        }))
    };
    page(&ui, Text::MonitorTitle, false, main)
}

/// One monitor, with its choices. `chosen` is the health page an admin
/// chose, `usual` its integration's (issue #60).
fn monitor_item(
    ui: &Ui,
    monitor: &Monitor,
    chosen: Option<uptime::health::Health>,
    usual: Option<uptime::health::Health>,
    timing: &uptime::timing::Timing,
) -> Markup {
    let web = uptime::probes::Probe::parse(&monitor.address).is_none();
    let chosen = chosen.unwrap_or_else(|| uptime::health::Health {
        path: String::new(),
        expect: None,
        or_path: None,
    });
    html! {
        section.message.uptime-monitor {
            form method="post" action=(ADMIN_UPTIME_SAVE) {
                (hidden_field("address", &monitor.address))
                div.field {
                    label.label for=(["name-", &monitor.address].concat()) { (ui.t(Text::UptimeNameLabel)) }
                    input.text-input type="text" id=(["name-", &monitor.address].concat()) name="name" value=(monitor.name) maxlength="60";
                }
                div.choice {
                    input type="checkbox" id=(["status-", &monitor.address].concat()) name="on_status" value="1" checked[monitor.on_status];
                    label for=(["status-", &monitor.address].concat()) { (ui.t(Text::UptimeOnStatusLabel)) }
                }
                div.choice {
                    input type="checkbox" id=(["skip-", &monitor.address].concat()) name="skip" value="1" checked[monitor.skip];
                    label for=(["skip-", &monitor.address].concat()) { (ui.t(Text::UptimeSkipLabel)) }
                }
                // Its own timing and rules (Uptime Kuma parity, U2).
                details.uptime-timing open[*timing != uptime::timing::Timing::default()] {
                    summary { (ui.t(Text::UptimeTimingSummary)) }
                    div.field {
                        label.label for=(["every-", &monitor.address].concat()) { (ui.t(Text::UptimeEveryLabel)) }
                        input.text-input type="number" id=(["every-", &monitor.address].concat()) name="every_minutes"
                            min=(uptime::timing::MIN_EVERY) max=(uptime::timing::MAX_EVERY) value=(timing.every_minutes);
                    }
                    div.field {
                        label.label for=(["retries-", &monitor.address].concat()) { (ui.t(Text::UptimeRetriesLabel)) }
                        p.hint { (ui.t(Text::UptimeRetriesHint)) }
                        input.text-input type="number" id=(["retries-", &monitor.address].concat()) name="retries"
                            min="0" max=(uptime::timing::MAX_RETRIES) value=(timing.retries);
                    }
                    div.field {
                        label.label for=(["timeout-", &monitor.address].concat()) { (ui.t(Text::UptimeTimeoutLabel)) }
                        p.hint { (ui.t(Text::UptimeTimeoutHint)) }
                        input.text-input type="number" id=(["timeout-", &monitor.address].concat()) name="timeout_seconds"
                            min="0" max=(uptime::timing::MAX_TIMEOUT) value=(timing.timeout_seconds);
                    }
                    div.field {
                        label.label for=(["resend-", &monitor.address].concat()) { (ui.t(Text::UptimeResendLabel)) }
                        p.hint { (ui.t(Text::UptimeResendHint)) }
                        input.text-input type="number" id=(["resend-", &monitor.address].concat()) name="resend_every"
                            min="0" max=(uptime::timing::MAX_RESEND) value=(timing.resend_every);
                    }
                    @if web {
                        div.field {
                            label.label for=(["accepted-", &monitor.address].concat()) { (ui.t(Text::UptimeAcceptedLabel)) }
                            p.hint { (ui.t(Text::UptimeAcceptedHint)) }
                            input.text-input type="text" id=(["accepted-", &monitor.address].concat()) name="accepted"
                                maxlength="200" value=(uptime::timing::accepted_text(&timing.accepted));
                        }
                    }
                    div.choice {
                        input type="checkbox" id=(["upside-", &monitor.address].concat()) name="upside_down" value="1" checked[timing.upside_down];
                        label for=(["upside-", &monitor.address].concat()) { (ui.t(Text::UptimeUpsideDownLabel)) }
                    }
                }
                @if web {
                    div.field {
                        label.label for=(["path-", &monitor.address].concat()) { (ui.t(Text::UptimeHealthPathLabel)) }
                        p.hint {
                            @match &usual {
                                Some(usual) => {
                                    (ui.t_with(Text::UptimeHealthDefaultHint, &usual.path))
                                    @if let Some(word) = &usual.expect { (' ') (ui.t_with(Text::UptimeHealthDefaultWordHint, word)) }
                                }
                                None => (ui.t(Text::UptimeHealthPathHint)),
                            }
                        }
                        input.text-input type="text" id=(["path-", &monitor.address].concat()) name="path" value=(chosen.path) maxlength="512" placeholder=(usual.as_ref().map_or("/", |usual| usual.path.as_str()));
                    }
                    div.field {
                        label.label for=(["expect-", &monitor.address].concat()) { (ui.t(Text::UptimeHealthExpectLabel)) }
                        p.hint { (ui.t(Text::UptimeHealthExpectHint)) }
                        input.text-input type="text" id=(["expect-", &monitor.address].concat()) name="expect" value=(chosen.expect.as_deref().unwrap_or("")) maxlength=(uptime::health::MOST_EXPECT_CHARS);
                    }
                }
                @if web {
                    div.field {
                        label.label for=(["json-path-", &monitor.address].concat()) { (ui.t(Text::UptimeJsonPathLabel)) }
                        p.hint { (ui.t(Text::UptimeJsonPathHint)) }
                        input.text-input type="text" id=(["json-path-", &monitor.address].concat()) name="json_path" value=(timing.json_path) maxlength=(uptime::health::MOST_JSON_PATH_CHARS) autocomplete="off" spellcheck="false";
                    }
                    div.field {
                        label.label for=(["json-value-", &monitor.address].concat()) { (ui.t(Text::UptimeJsonValueLabel)) }
                        input.text-input type="text" id=(["json-value-", &monitor.address].concat()) name="json_value" value=(timing.json_value) maxlength=(uptime::health::MOST_JSON_VALUE_CHARS) autocomplete="off";
                    }
                }
                @if web {
                    div.field {
                        label.label for=(["proxy-", &monitor.address].concat()) { (ui.t(Text::UptimeProxyLabel)) }
                        p.hint { (ui.t(Text::UptimeProxyHint)) }
                        input.text-input type="text" id=(["proxy-", &monitor.address].concat()) name="proxy" value=(timing.proxy) maxlength=(uptime::timing::MOST_PROXY_CHARS) autocomplete="off" spellcheck="false" placeholder="http://192.0.2.9:3128";
                    }
                }
                (submit_button(ui, Text::UptimeSaveButton))
            }
        }
    }
}

/// `POST /admin/uptime/save`: one monitor's name and choices (two-step,
/// logged).
pub async fn save(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let address = answer(&answers, "address").to_string();
    let name = answer(&answers, "name").trim().to_string();
    let name_ok =
        !name.is_empty() && name.chars().count() <= 60 && !name.chars().any(char::is_control);
    if !name_ok {
        return redirect(&[check_link(&address), "&notice=name-refused".to_string()].concat());
    }
    let (skip, on_status) = (
        answer(&answers, "skip") == "1",
        answer(&answers, "on_status") == "1",
    );
    let (path, expect) = (
        answer(&answers, "path").to_string(),
        answer(&answers, "expect").to_string(),
    );
    // Its timing and rules (U2): refused whole, nothing saved.
    let Ok(timing) = uptime::timing::check(&uptime::timing::TimingForm {
        every_minutes: answer(&answers, "every_minutes").to_string(),
        retries: answer(&answers, "retries").to_string(),
        timeout_seconds: answer(&answers, "timeout_seconds").to_string(),
        accepted: answer(&answers, "accepted").to_string(),
        resend_every: answer(&answers, "resend_every").to_string(),
        upside_down: answer(&answers, "upside_down") == "1",
        json_path: answer(&answers, "json_path").to_string(),
        json_value: answer(&answers, "json_value").to_string(),
        proxy: answer(&answers, "proxy").to_string(),
    }) else {
        return redirect(&[check_link(&address), "&notice=timing-refused".to_string()].concat());
    };
    let address_back = address.clone();
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            // The health page first (issue #60): refused, nothing is saved.
            let page = match uptime::health::choose(&transaction, &address, &path, &expect)? {
                Ok(page) => page,
                Err(_) => return Ok(false),
            };
            if let Some((before, after)) = page {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some((&before, &uptime::health::log_entry(&name, &after))),
                    from,
                )?;
            }
            let timing_before = uptime::timing::read(&transaction, &address)?;
            if timing_before != timing && uptime::timing::set(&transaction, &address, &timing)? {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some(("", &name)),
                    from,
                )?;
            }
            if uptime::set_choices(&transaction, &address, &name, skip, on_status)? {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some(("", &name)),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(true)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(true) => redirect(&[ADMIN_UPTIME, "?notice=saved"].concat()),
        Ok(false) => redirect(
            &[
                check_link(&address_back),
                "&notice=health-refused".to_string(),
            ]
            .concat(),
        ),
    }
}

/// `POST /admin/uptime/status`: the status page's settings (two-step,
/// logged).
/// `POST /admin/uptime/status/incident` (two-step, logged): post or change
/// the incident on the status page, or mark it resolved (Status, 0.0.5).
pub async fn save_incident(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let resolve = answer(&answers, "do") == "resolve";
    let clean = |text: &str, most: usize| -> String {
        text.replace("\r\n", "\n")
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .take(most)
            .collect()
    };
    let title: String = clean(answer(&answers, "title"), INCIDENT_TITLE_MAX)
        .replace('\n', crate::machines::words::SPACE)
        .trim()
        .to_string();
    let body = clean(answer(&answers, "body"), MESSAGE_MAX);
    let style = IncidentStyle::parse(answer(&answers, "style"));
    if !resolve && title.is_empty() {
        return redirect(&[ADMIN_UPTIME_STATUS, "#incident"].concat());
    }
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let at_text = at.to_string();
            let values: [(&str, &str); 4] = if resolve {
                [
                    (INCIDENT_TITLE, ""),
                    (INCIDENT_BODY, ""),
                    (INCIDENT_STYLE, ""),
                    (INCIDENT_AT, ""),
                ]
            } else {
                [
                    (INCIDENT_TITLE, title.as_str()),
                    (INCIDENT_BODY, body.as_str()),
                    (INCIDENT_STYLE, style.word()),
                    (INCIDENT_AT, at_text.as_str()),
                ]
            };
            for (key, value) in values {
                transaction.execute(uptime::SETTING_UPSERT, (key, value))?;
            }
            record_admin_change(
                &transaction,
                at,
                &admin,
                Event::SettingChanged,
                uptime::STATUS_LOG_SUBJECT,
                Some((
                    "",
                    if resolve {
                        uptime::STATUS_LOG_RESOLVED
                    } else {
                        title.as_str()
                    },
                )),
                from,
            )?;
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_UPTIME_STATUS, "?notice=saved#incident"].concat()),
    }
}

pub async fn save_status(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let show = answer(&answers, "show").to_string();
    let message: String = answer(&answers, "message")
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(MESSAGE_MAX)
        .collect();
    let (on, access) = match show.as_str() {
        "everyone" => ("1", "everyone"),
        "signed_in" => ("1", "signed_in"),
        _ => ("0", "everyone"),
    };
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            for (key, value) in [
                (STATUS_ON, on),
                (STATUS_ACCESS, access),
                (STATUS_MESSAGE, message.as_str()),
            ] {
                transaction.execute(uptime::SETTING_UPSERT, (key, value))?;
            }
            record_admin_change(
                &transaction,
                at,
                &admin,
                Event::SettingChanged,
                uptime::STATUS_LOG_SUBJECT,
                Some(("", show.as_str())),
                from,
            )?;
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_UPTIME_STATUS, "?notice=saved"].concat()),
    }
}

/// `GET /status`: the status page, if it is on and this visitor may see it.
/// Only the names the admin chose are shown: no addresses, no times.
pub async fn status(context: Context) -> Response {
    // Settings first: an off or members-only page does no other work
    // (review, 2026-11-18).
    let settings = match context.state.db.read(status_settings).await {
        Ok(settings) => settings,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    if !settings.on {
        // Off: the same answer as any address that isn't there.
        return super::not_found::show(
            context,
            axum::http::Method::GET,
            axum::http::Uri::from_static(STATUS),
        )
        .await;
    }
    if settings.signed_in_only && context.session.is_none() {
        return redirect(&sign_in_then(STATUS));
    }
    let at = now();
    let (listed, incidents, maintenance) = match context
        .state
        .db
        .read(move |db| {
            let listed = uptime::listed(db, at)?;
            let maintenance = public_maintenance(db, &listed, at)?;
            Ok((listed, uptime::past_incidents(db, at)?, maintenance))
        })
        .await
    {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let listed: Vec<&Monitor> = listed.iter().collect();
    // Only a real "down" counts (not "not checked yet"), and with nothing
    // known to be up either, neither is said: each line shows its "?".
    let all_up = !listed.iter().any(|monitor| monitor.up == Some(false));
    let any_known = listed.iter().any(|monitor| monitor.up.is_some());
    let main = html! {
        h1 { (ui.t(Text::StatusTitle)) }
        @if listed.is_empty() {
            // #323 (j): admins are led to choose what is checked.
            @if ui.shell.who == crate::web::shell::Who::Admin {
                (crate::web::ui::empty_state(&ui, Text::StatusNothingYet, Text::StatusNothingYetAdminHow, Some(crate::web::pages::common::ADMIN_UPTIME)))
            } @else {
                div.empty-state { p { strong { (ui.t(Text::StatusNothingYet)) } } }
            }
        }
        @if any_known {
            (notice(&ui, if all_up { NoticeKind::Done } else { NoticeKind::Important },
                if all_up { Text::StatusAllUp } else { Text::StatusSomeDown }))
        }
        @if let Some(incident) = &settings.incident {
            (incident_card(&ui, incident))
        }
        @if !settings.message.trim().is_empty() {
            div.status-message { (super::site_pages::draw_message(&settings.message)) }
        }
        @if !maintenance.is_empty() {
            section.status-maintenance aria-labelledby="status-maintenance" {
                h2 #status-maintenance { (ui.t(Text::StatusMaintenanceHeading)) }
                ul {
                    @for (on, starts, ends, names) in &maintenance {
                        li {
                            @if *on {
                                (crate::web::pieces::chips::state(crate::web::pieces::chips::State::Paused, &ui.t(Text::StatusMaintenanceNow)))
                            } @else {
                                (crate::web::pieces::chips::state(crate::web::pieces::chips::State::Unknown, &ui.t(Text::StatusMaintenancePlanned)))
                            }
                            (' ')
                            @if let Some(start) = starts {
                                @let from = Moment::in_zone(*start, &ui.time_zone);
                                time datetime=(from.machine) { (from.shown) }
                                @if let Some(end) = ends {
                                    @let until = Moment::in_zone(*end, &ui.time_zone);
                                    (' ') ('\u{2013}') (' ') time datetime=(until.machine) { (until.shown) }
                                }
                                (' ')
                            }
                            (ui.t_with(Text::StatusMaintenanceFor, &names.join(crate::machines::words::LIST_JOIN)))
                        }
                    }
                }
            }
        }
        @for monitor in &listed {
            (status_row(&ui, monitor, 2))
        }
        @if !listed.is_empty() {
            section.status-past aria-labelledby="status-past" {
                h2 #status-past { (ui.t(Text::StatusPastHeading)) }
                @if incidents.is_empty() {
                    p { (ui.t(Text::StatusPastNone)) }
                } @else {
                    ul {
                        @for incident in &incidents {
                            @let when = Moment::in_zone(incident.since, &ui.time_zone);
                            @let length = incident.seconds.map(uptime::duration_words);
                            li { time datetime=(when.machine) { (when.shown) } (' ') (uptime::words::incident_line(&incident.name, length.as_deref())) }
                        }
                    }
                }
            }
        }
    };
    page_titled(&ui, &ui.t(Text::StatusTitle), false, main)
}

/// `GET` or `POST /heartbeat/{secret}`: a job ran (no session; the secret
/// address is the only way in, and it can only say how the job went).
pub async fn heartbeat(
    context: Context,
    method: axum::http::Method,
    axum::extract::Path(secret): axum::extract::Path<String>,
    body: axum::body::Body,
) -> Response {
    heartbeat_signal(
        context,
        method,
        secret,
        (uptime::heartbeats::Signal::Ran, None),
        body,
    )
    .await
}

/// `/heartbeat/{secret}/start`, `/fail`, and `/<exit code>` (Status, 0.0.5): a
/// job started, says it failed, or gives the code it ended with (0 is ran).
pub async fn heartbeat_with(
    context: Context,
    method: axum::http::Method,
    axum::extract::Path((secret, signal)): axum::extract::Path<(String, String)>,
    body: axum::body::Body,
) -> Response {
    use axum::response::IntoResponse;
    match uptime::heartbeats::Signal::from_path(&signal) {
        Some(signal) => heartbeat_signal(context, method, secret, signal, body).await,
        None => axum::http::StatusCode::NOT_FOUND.into_response(),
    }
}

/// The first bytes of a ping's body, and no more: the rest is never read, so
/// a job sending a whole log costs no more than one sending a line.
async fn first_bytes(body: axum::body::Body, most: usize) -> Vec<u8> {
    use futures_util::StreamExt;
    let mut stream = body.into_data_stream();
    let mut kept = Vec::new();
    while kept.len() < most {
        match stream.next().await {
            Some(Ok(chunk)) => kept.extend_from_slice(&chunk[..chunk.len().min(most - kept.len())]),
            _ => break,
        }
    }
    kept
}

async fn heartbeat_signal(
    context: Context,
    method: axum::http::Method,
    secret: String,
    (signal, exit_code): (uptime::heartbeats::Signal, Option<u8>),
    body: axum::body::Body,
) -> Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    if !uptime::heartbeats::looks_like_secret(&secret) {
        return StatusCode::NOT_FOUND.into_response();
    }
    // A read first: a secret no heartbeat has never takes the write connection.
    let asked = secret.clone();
    match context
        .state
        .db
        .read(move |db| uptime::heartbeats::exists(db, &asked))
        .await
    {
        Ok(true) => {}
        Ok(false) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    // Only now is anything the job sent looked at: a made-up address never
    // gets its body read.
    let rid = context.query.get("rid").map(str::to_string);
    if rid
        .as_deref()
        .is_some_and(|rid| !uptime::heartbeats::valid_rid(rid))
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let note = if method == axum::http::Method::POST {
        uptime::heartbeats::clean_note(
            &first_bytes(body, uptime::heartbeats::MOST_NOTE_BYTES).await,
        )
    } else {
        String::new()
    };
    let at = now();
    let source = context.from.to_string();
    let pinged = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let found = uptime::heartbeats::signal_with(
                &transaction,
                &secret,
                at,
                signal,
                method.as_str(),
                &source,
                &uptime::heartbeats::Details {
                    exit_code,
                    rid: rid.as_deref(),
                    note: &note,
                },
            )?;
            transaction.commit()?;
            Ok(found)
        })
        .await;
    match pinged {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

/// `POST /admin/uptime/heartbeats/make` (two-step, logged): the page again,
/// with the new heartbeat's address shown this once.
pub async fn make_heartbeat(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let name = answer(&answers, "name").trim().to_string();
    let every: i64 = answer(&answers, "every").parse().unwrap_or(0);
    let grace: i64 = answer(&answers, "grace").parse().unwrap_or(-1);
    let schedule = schedule_answer(&answers);
    let max_run = answer(&answers, "max_run")
        .parse::<i64>()
        .ok()
        .filter(|run| *run > 0);
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let logged = name.clone();
    let made = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let made = uptime::heartbeats::make(
                &transaction,
                &logged,
                every,
                grace,
                uptime::heartbeats::Extra {
                    schedule: schedule
                        .as_ref()
                        .map(|(pattern, zone)| (pattern.as_str(), zone.as_str())),
                    max_run,
                },
                at,
            )?;
            if made.is_ok() {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::heartbeats::LOG_SUBJECT,
                    Some(("", &logged)),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(made)
        })
        .await;
    match made {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Err(uptime::heartbeats::Refused::ScheduleGrace)) => {
            redirect(&[HEARTBEAT_NEW, "&notice=heartbeat-grace"].concat())
        }
        Ok(Err(_)) => redirect(&[HEARTBEAT_NEW, "&notice=heartbeat-refused"].concat()),
        Ok(Ok(secret)) => draw(&context, None, Some((name, secret)), None).await,
    }
}

/// `POST /admin/uptime/heartbeats/remove` (two-step, logged).
pub async fn remove_heartbeat(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_UPTIME);
    };
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            if let Some(name) = uptime::heartbeats::remove(&transaction, id)? {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::heartbeats::LOG_SUBJECT,
                    Some((&name, "")),
                    from,
                )?;
            }
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_UPTIME, "?notice=heartbeat-removed#heartbeats"].concat()),
    }
}

/// The schedule and zone a form asked for, if it asked for a schedule.
fn schedule_answer(answers: &crate::web::form::FormAnswers) -> Option<(String, String)> {
    let pattern = answer(answers, "schedule").trim().to_string();
    (!pattern.is_empty()).then(|| (pattern, answer(answers, "zone").trim().to_string()))
}

/// Where a heartbeat's own page is, with a notice.
fn heartbeat_page(id: i64, notice: &str) -> String {
    [
        ADMIN_STATUS_HEARTBEAT,
        "?id=",
        &id.to_string(),
        "&notice=",
        notice,
    ]
    .concat()
}

/// `POST /admin/uptime/heartbeats/edit` (two-step, logged): a heartbeat's
/// name, times and tags. Its secret, pings and state stay.
pub async fn edit_heartbeat(who: TwoStepAdminSession, posted: Posted) -> Response {
    use axum::response::IntoResponse;
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_UPTIME);
    };
    let name = answer(&answers, "name").trim().to_string();
    let every: i64 = answer(&answers, "every").parse().unwrap_or(0);
    let grace: i64 = answer(&answers, "grace").parse().unwrap_or(-1);
    let schedule = schedule_answer(&answers);
    let max_run = answer(&answers, "max_run")
        .parse::<i64>()
        .ok()
        .filter(|run| *run > 0);
    let mut tags = Vec::new();
    for word in answers.all("tag") {
        match word.parse::<i64>() {
            Ok(tag) if tag > 0 => tags.push(tag),
            _ => return axum::http::StatusCode::BAD_REQUEST.into_response(),
        }
    }
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let logged = name.clone();
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let changed = uptime::heartbeats::update(
                &transaction,
                id,
                &logged,
                every,
                grace,
                uptime::heartbeats::Extra {
                    schedule: schedule
                        .as_ref()
                        .map(|(pattern, zone)| (pattern.as_str(), zone.as_str())),
                    max_run,
                },
                at,
            )?;
            let old = match changed {
                Ok(old) => old,
                Err(uptime::heartbeats::Refused::ScheduleGrace) => return Ok("grace"),
                Err(_) => return Ok("refused"),
            };
            if !uptime::groups::assign_tags(&transaction, &uptime::heartbeats::address(id), &tags)?
            {
                return Ok("refused");
            }
            record_admin_change(
                &transaction,
                at,
                &admin,
                Event::SettingChanged,
                uptime::heartbeats::LOG_SUBJECT,
                Some((&old, &logged)),
                from,
            )?;
            transaction.commit()?;
            Ok("saved")
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(notice) => redirect(&heartbeat_page(id, notice)),
    }
}

/// `POST /admin/uptime/heartbeats/pause` (two-step, logged): pause it
/// (`do=pause`) or resume it (`do=resume`).
pub async fn pause_heartbeat(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_UPTIME);
    };
    let pause = answer(&answers, "do") != "resume";
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let found = uptime::heartbeats::set_paused(&transaction, id, pause, at)?;
            if let Some(name) = &found {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::heartbeats::LOG_SUBJECT,
                    Some((name, if pause { "paused" } else { "resumed" })),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(found.is_some())
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(false) => redirect(ADMIN_UPTIME),
        Ok(true) => redirect(&heartbeat_page(
            id,
            if pause { "paused" } else { "resumed" },
        )),
    }
}

/// `POST /admin/uptime/checks/add` (two-step, logged): a TCP, DNS or ping
/// check.
pub async fn add_port_check(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let kind = uptime::probes::Kind::from_key(answer(&answers, "kind"))
        .unwrap_or(uptime::probes::Kind::Tcp);
    // Refused: back to the form that was used.
    let refused = [
        ADMIN_UPTIME_NEW,
        "?kind=",
        kind.key(),
        "&notice=check-refused",
    ]
    .concat();
    let name = answer(&answers, "name").trim().to_string();
    let host = answer(&answers, "host").to_string();
    let port_text = answer(&answers, "port").trim().to_string();
    // An empty port is "none given"; anything else must be a port.
    let port: Option<Option<u16>> = if port_text.is_empty() {
        Some(None)
    } else {
        port_text.parse::<u16>().ok().map(Some)
    };
    let Some(port) = port else {
        return redirect(&refused);
    };
    // A ping check that could never pass isn't added (the form says why).
    if kind == uptime::probes::Kind::Ping && !uptime::probes::ping_allowed() {
        return redirect(&refused);
    }
    let probe = if kind == uptime::probes::Kind::Dns {
        // None given: an address, as the form has it first.
        let record = match answer(&answers, "record") {
            "" => Some(uptime::probes::Record::A),
            key => uptime::probes::Record::from_key(key),
        };
        let Some(record) = record else {
            return redirect(&refused);
        };
        uptime::probes::dns_from(
            &host,
            port,
            answer(&answers, "lookup"),
            record,
            answer(&answers, "wanted"),
        )
    } else if let uptime::probes::Kind::Database(database) = kind {
        uptime::probes::database_from(
            database,
            &host,
            port,
            answer(&answers, "dbname"),
            answer(&answers, "secure") == "on",
        )
    } else {
        uptime::probes::probe_from(kind, &host, port, None)
    };
    let probe = match probe {
        Ok(probe) => probe,
        Err(_) => return redirect(&refused),
    };
    // A database check's account, and its password sealed for this check's
    // address: never kept, shown or logged in the clear.
    let login = if matches!(probe, uptime::probes::Probe::Database { .. }) {
        let password = answer(&answers, "password");
        let user = answer(&answers, "user").trim();
        // Redis may have only a password.
        let user = if user.is_empty()
            && kind == uptime::probes::Kind::Database(uptime::probes::DbKind::Redis)
        {
            String::new()
        } else if let Some(user) = uptime::probes::login_name_ok(user) {
            user
        } else {
            return redirect(&refused);
        };
        if password.len() > uptime::probes::MOST_PASSWORD_BYTES
            || password.chars().any(char::is_control)
        {
            return redirect(&refused);
        }
        let sealed = if password.is_empty() {
            None
        } else {
            match context
                .state
                .auth
                .check_sealer()
                .seal(&probe.address(), password)
            {
                Ok(sealed) => Some(sealed),
                Err(_) => return redirect(&refused),
            }
        };
        Some(uptime::probes::Login { user, sealed })
    } else {
        None
    };
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let added = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let added = uptime::probes::save_with(&transaction, &name, probe, login.as_ref(), at)?;
            if let Ok(probe) = &added {
                let entry = uptime::probes::log_entry(&name, probe);
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::probes::LOG_SUBJECT,
                    Some(("", &entry)),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(added.is_ok())
        })
        .await;
    match added {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(false) => redirect(&refused),
        Ok(true) => redirect(&[ADMIN_UPTIME, "?notice=check-added#checks"].concat()),
    }
}

/// `POST /admin/uptime/checks/login` (two-step, logged): a database check's
/// account, and its password if one is given (empty keeps the saved one, the
/// box "remove" takes it away). The check stays the same row, so its history
/// stays. The password is sealed for the check's address and goes nowhere
/// else: the activity log gets the account and only "a new password".
pub async fn change_port_login(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_UPTIME);
    };
    let user = answer(&answers, "user").to_string();
    let password = answer(&answers, "password").to_string();
    let remove = answer(&answers, "remove_password") == "on";
    let sealer = context.state.auth.check_sealer();
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let address = uptime::probes::list(&transaction)?
                .into_iter()
                .find(|check| check.id == id)
                .map(|check| check.probe.address());
            let way = if !password.is_empty() {
                uptime::probes::Password::New(&password)
            } else if remove {
                uptime::probes::Password::Remove
            } else {
                uptime::probes::Password::Keep
            };
            let changed = uptime::probes::set_login(&transaction, &sealer, id, &user, way)?;
            if let Ok(changed) = &changed {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::probes::LOG_SUBJECT,
                    Some((&changed.before, &changed.after)),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok((address, changed.is_ok()))
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok((None, _)) => redirect(ADMIN_UPTIME),
        Ok((Some(address), changed)) => {
            let notice = if changed {
                "login-changed"
            } else {
                "login-refused"
            };
            redirect(&[&check_link(&address), "&notice=", notice].concat())
        }
    }
}

/// `POST /admin/uptime/checks/remove` (two-step, logged).
pub async fn remove_port_check(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_UPTIME);
    };
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let had = uptime::probes::list(&transaction)?
                .into_iter()
                .find(|check| check.id == id)
                .map(|check| (check.probe.address(), check.name));
            if let Some(name) = uptime::probes::remove(&transaction, id)? {
                // An app at the same address doesn't bring the check back.
                if let Some(had) = &had {
                    uptime::removed::note(&transaction, std::slice::from_ref(had), at)?;
                }
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::probes::LOG_SUBJECT,
                    Some((&name, "")),
                    from,
                )?;
            }
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_UPTIME, "?notice=check-removed#checks"].concat()),
    }
}

/// `GET /metrics` (step 49f): Bottleship's own numbers for Prometheus,
/// with a scrape token. Wrong tokens count against the same limit as the
/// API's.
pub async fn metrics(context: Context, headers: axum::http::HeaderMap) -> Response {
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    // Switched off in Optional features (#301): the same not-found page as
    // any address that isn't there, for everyone, before the token is read.
    match Features::load(&context.state.db).await {
        Ok(on) if on.metrics => {}
        Ok(_) => return crate::web::pages::not_found::missing(&context).await,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let Some(secret) = crate::own_metrics::from_headers(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, crate::tokens::CHALLENGE)],
        )
            .into_response();
    };
    let (from, at) = (context.from, now());
    // An address that must wait is told so from a read, before it can take
    // the one writer (#214, as #136 did for the API).
    let waiting = context
        .state
        .db
        .read(move |db| crate::tokens::must_wait(db, from, at))
        .await;
    match waiting {
        Ok(false) => {}
        Ok(true) => return StatusCode::TOO_MANY_REQUESTS.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let answered = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            if crate::tokens::must_wait(&transaction, from, at)? {
                return Ok(Err(StatusCode::TOO_MANY_REQUESTS));
            }
            let answer = if crate::own_metrics::check(&transaction, &secret, at)? {
                Ok(crate::own_metrics::render(&transaction)?)
            } else {
                crate::tokens::wrong_guess(&transaction, from, at)?;
                Err(StatusCode::UNAUTHORIZED)
            };
            transaction.commit()?;
            Ok(answer)
        })
        .await;
    match answered {
        Ok(Ok(text)) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, crate::own_metrics::CONTENT_TYPE),
                (header::CACHE_CONTROL, crate::own_metrics::CACHE),
            ],
            text,
        )
            .into_response(),
        Ok(Err(status)) => status.into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

/// `POST /admin/uptime/metrics/make` (two-step, logged): the page again,
/// with the new scrape token shown this once.
pub async fn make_scrape_token(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    if let Some(refused) = super::admin_features::off(&context, |on| on.metrics).await {
        return refused;
    }
    let name = answer(&answers, "name").trim().to_string();
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let logged = name.clone();
    let made = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let made = crate::own_metrics::make(&transaction, &logged, at)?;
            if made.is_ok() {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    crate::own_metrics::LOG_SUBJECT,
                    Some(("", &logged)),
                    from,
                )?;
                // A long-lived token: the Admin hears of it (#212).
                crate::auth::tell_admin(&transaction, admin.account_id(), at, |co_admin| {
                    crate::auth::co_admin::said::metrics_token(co_admin, true, &logged)
                })?;
            }
            transaction.commit()?;
            Ok(made)
        })
        .await;
    match made {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Err(_)) => redirect(&[ADMIN_UPTIME, "?notice=metrics-refused#metrics"].concat()),
        Ok(Ok(secret)) => draw(&context, None, None, Some((name, secret))).await,
    }
}

/// `POST /admin/uptime/metrics/remove` (two-step, logged).
pub async fn remove_scrape_token(
    who: TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    let Posted { context, answers } = posted;
    if let Some(refused) = super::admin_features::off(&context, |on| on.metrics).await {
        return refused;
    }
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_UPTIME);
    };
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            if let Some(name) = crate::own_metrics::remove(&transaction, id)? {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    crate::own_metrics::LOG_SUBJECT,
                    Some((&name, "")),
                    from,
                )?;
                crate::auth::tell_admin(&transaction, admin.account_id(), at, |co_admin| {
                    crate::auth::co_admin::said::metrics_token(co_admin, false, &name)
                })?;
            }
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_UPTIME, "?notice=metrics-removed#metrics"].concat()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use crate::web::form::FormAnswers;

    #[test]
    fn a_check_is_filled_in_only_with_checked_values() {
        let good = CheckPrefill::from_query(&FormAnswers::parse(
            "host=192.168.1.5&port=8096&name=den-pi",
        ));
        assert_eq!(
            (good.host.as_str(), good.port.as_str(), good.name.as_str()),
            ("192.168.1.5", "8096", "den-pi")
        );
        let bad = CheckPrefill::from_query(&FormAnswers::parse(
            "host=evil.example%22&port=0&name=a%0ab",
        ));
        assert!(bad.host.is_empty() && bad.port.is_empty() && bad.name.is_empty());
        let long = "x".repeat(uptime::probes::MOST_NAME_CHARS + 1);
        let too_long =
            CheckPrefill::from_query(&FormAnswers::parse(&["port=99999&name=", &long].concat()));
        assert!(too_long.port.is_empty() && too_long.name.is_empty());
    }
}
