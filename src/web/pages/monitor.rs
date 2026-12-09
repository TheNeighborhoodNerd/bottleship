//! The uptime monitor (2026-11-25: "it looks like the settings are on the
//! same page as the monitor … I also see no evidence that it works"): what
//! is up and down, when each address was last asked and what it answered,
//! and a button to check everything now. Admins only, like Settings →
//! Uptime, where checks are added and changed; this page changes nothing
//! but runs a round of checks.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::uptime::{self, Beat, Monitor, Slot};
use crate::web::clock::Moment;
use crate::web::pages::common::{
    ADMIN_ALERTS_PAGE, ADMIN_MONITOR, ADMIN_MONITOR_ALERTS, ADMIN_MONITOR_CHECK,
    ADMIN_MONITOR_ITEM, ADMIN_UPTIME, ADMIN_UPTIME_CHECK, STATUS, answer, redirect, server_error,
};
use crate::web::pages::uptime_pages::{light, percent_of, strip};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page, submit_button};
use crate::web::{Context, Posted, now};

/// The fewest seconds between two rounds started by hand, so the button
/// can't be used to make Bottleship hammer the apps it checks.
pub const CHECK_NOW_GAP: i64 = 15;

/// When the last round started by hand ended.
static LAST_BY_HAND: AtomicI64 = AtomicI64::new(0);
/// Whether a round started by hand is still running.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Whether a round started with the button is still running.
pub fn round_running() -> bool {
    RUNNING.load(Ordering::Acquire)
}

/// What the page shows about one monitor beyond [`Monitor`].
struct Seen<'a> {
    /// When it was last asked.
    last_at: Option<i64>,
    /// Its last checks, oldest first (the heartbeat bar).
    beats: &'a [Beat],
    /// Its last day, slot by slot (the response line).
    slots: &'a [Slot],
}

/// Which monitors the list shows (Uptime Kuma's status filter; K§7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Showing {
    All,
    Up,
    Down,
    Paused,
}

impl Showing {
    fn parse(word: &str) -> Self {
        match word {
            "up" => Self::Up,
            "down" => Self::Down,
            "paused" => Self::Paused,
            _ => Self::All,
        }
    }
    fn word(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Up => "up",
            Self::Down => "down",
            Self::Paused => "paused",
        }
    }
    fn text(self) -> Text {
        match self {
            Self::All => Text::MonitorAllFilter,
            Self::Up => Text::MonitorUpCount,
            Self::Down => Text::MonitorDownCount,
            Self::Paused => Text::MonitorPausedFilter,
        }
    }
    fn keeps(self, monitor: &Monitor) -> bool {
        match self {
            Self::All => true,
            Self::Up => monitor.up == Some(true),
            Self::Down => monitor.up == Some(false),
            Self::Paused => monitor.skip,
        }
    }
}

/// A monitor's light: up, down, not checked, or pending (missed, being
/// tried again, not down yet; U2).
fn state_light(ui: &Ui, monitor: &Monitor) -> Markup {
    if monitor.pending {
        html! { span.status-light.status-pending { (ui.t(Text::MonitorPending)) } }
    } else {
        light(ui, monitor.up)
    }
}

/// The last checks as Uptime Kuma's heartbeat bar: a mark for each, its
/// time and answer as the tooltip, and the count in words for screen
/// readers (the bar itself is hidden from them).
fn beat_bar(ui: &Ui, beats: &[Beat]) -> Markup {
    let answered = beats.iter().filter(|beat| beat.up).count();
    html! {
        @if !beats.is_empty() {
            div.beat-wrap {
                ol.beat-bar aria-hidden="true" {
                    @for beat in beats {
                        @let when = Moment::in_zone(beat.at, &ui.time_zone);
                        @let tip = match (beat.up, beat.ms) {
                            (true, Some(ms)) => [when.shown.as_str(), &ui.t(Text::LinkSeparator), &ui.t_with(Text::MonitorAnsweredIn, &ms.to_string())].concat(),
                            // Upside down: up with no answer.
                            (true, None) => [when.shown.as_str(), &ui.t(Text::LinkSeparator), &ui.t(Text::UptimeUp)].concat(),
                            (false, _) => [when.shown.as_str(), &ui.t(Text::LinkSeparator), &ui.t(Text::UptimeDown)].concat(),
                        };
                        li.beat.beat-down[!beat.up] title=(tip) {}
                    }
                }
                p.visually-hidden { (ui.t_with(Text::MonitorBeatsSummary, &[answered.to_string(), "/".to_string(), beats.len().to_string()].concat())) }
            }
        }
    }
}

/// The last day's response times as a line (the server draws it), with
/// red marks where a check failed.
fn spark(slots: &[Slot], at: i64) -> Markup {
    let points = uptime::spark_points(slots, at);
    html! {
        @if !points.is_empty() {
            svg.monitor-spark viewBox=(uptime::SPARK_VIEW_BOX) preserveAspectRatio="none" aria-hidden="true" focusable="false" {
                @if let Some((x, y)) = points.split_once(',').filter(|_| !points.contains(' ')) {
                    // One point makes no line: a dot until there is a second.
                    circle cx=(x) cy=(y) r="1.5" {}
                } @else {
                    polyline points=(points) {}
                }
            }
        }
    }
}

/// "20 seconds ago", or "just now" under a second.
fn ago(ui: &Ui, now: i64, at: i64) -> Markup {
    let moment = Moment::in_zone(at, &ui.time_zone);
    let words = if now - at < 1 {
        ui.t(Text::MonitorJustNow).into_owned()
    } else {
        ui.t_with(Text::MonitorAgo, &uptime::duration_words(now - at))
    };
    html! { time datetime=(moment.machine) title=(moment.shown) { (words) } }
}

/// `GET /admin/monitor`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("checking") => Some((NoticeKind::Done, Text::MonitorCheckingNotice)),
        Some("wait") => Some((NoticeKind::Important, Text::MonitorWaitNotice)),
        _ => None,
    };
    let at = now();
    let found = context
        .state
        .db
        .read(move |db| {
            Ok((
                uptime::monitors(db, at)?,
                uptime::last_checks(db)?,
                uptime::heartbeats::list(db)?,
                uptime::recent_beats(db)?,
                uptime::all_day_slots(db, at)?,
            ))
        })
        .await;
    let (mut monitors, last, beats, recent, slots) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let seen = |monitor: &Monitor| Seen {
        last_at: last
            .iter()
            .find(|(address, _)| *address == monitor.address)
            .map(|(_, at)| *at),
        beats: recent
            .iter()
            .find(|(address, _)| *address == monitor.address)
            .map_or(&[][..], |(_, beats)| beats.as_slice()),
        slots: slots
            .iter()
            .find(|(address, _)| *address == monitor.address)
            .map_or(&[][..], |(_, slots)| slots.as_slice()),
    };
    // Down first, then by name, as Uptime Kuma's list (K§7.2).
    monitors.sort_by_key(|m| (m.up != Some(false), m.name.to_lowercase()));
    let showing = Showing::parse(context.query.get("show").unwrap_or("all"));
    let wanted = context.query.get("q").unwrap_or("").trim().to_lowercase();
    let listed: Vec<&Monitor> = monitors
        .iter()
        .filter(|m| showing.keeps(m))
        .filter(|m| {
            wanted.is_empty()
                || m.name.to_lowercase().contains(&wanted)
                || m.address.to_lowercase().contains(&wanted)
        })
        .collect();
    let round = last.iter().map(|(_, at)| *at).max();
    let up = monitors.iter().filter(|m| m.up == Some(true)).count();
    let down = monitors.iter().filter(|m| m.up == Some(false)).count();
    let unknown = monitors.len() - up - down;
    let pending = monitors.iter().filter(|m| m.pending).count();
    let late = beats.iter().filter(|beat| beat.late).count();
    let ui = Ui::current();
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::MonitorTitle), crate::web::ui::PageHead::lead(ui.t(Text::MonitorIntro))))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        div.monitor-summary {
            p.monitor-counts {
                span.monitor-count.count-up { strong { (up) } (' ') (ui.t(Text::MonitorUpCount)) }
                span.monitor-count.count-down[down > 0] { strong { (down) } (' ') (ui.t(Text::MonitorDownCount)) }
                @if unknown > 0 {
                    span.monitor-count { strong { (unknown) } (' ') (ui.t(Text::MonitorUnknownCount)) }
                }
                @if pending > 0 {
                    span.monitor-count.count-pending { strong { (pending) } (' ') (ui.t(Text::MonitorPendingCount)) }
                }
                @if late > 0 {
                    span.monitor-count.count-down { strong { (late) } (' ') (ui.t(Text::MonitorLateCount)) }
                }
            }
            p.monitor-round {
                @match round {
                    Some(round) => {
                        (ui.t(Text::MonitorLastRound)) (' ') (ago(&ui, at, round)) ('.') (' ')
                        (ui.t(Text::MonitorEveryMinute))
                    }
                    None => (ui.t(Text::MonitorNoRoundYet)),
                }
            }
            form.monitor-check method="post" action=(ADMIN_MONITOR_CHECK) {
                (submit_button(&ui, Text::MonitorCheckNow))
            }
        }
        @if monitors.is_empty() && beats.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::UptimeNone, Text::UptimeNoneHow, Some(crate::web::pages::common::ADMIN_DASHBOARDS)))
        }
        @if !monitors.is_empty() {
            div.monitor-tools {
                form.monitor-find method="get" action=(ADMIN_MONITOR) role="search" {
                    label.visually-hidden for="monitor-q" { (ui.t(Text::MonitorSearchLabel)) }
                    input.text-input #monitor-q type="search" name="q" value=(wanted) placeholder=(ui.t(Text::MonitorSearchLabel));
                    input type="hidden" name="show" value=(showing.word());
                    button.button.button-secondary type="submit" { (ui.t(Text::MonitorSearchButton)) }
                }
                nav.net-filters aria-label=(ui.t(Text::MonitorFiltersLabel)) {
                    ul {
                        @for choice in [Showing::All, Showing::Up, Showing::Down, Showing::Paused] {
                            li {
                                a href=([ADMIN_MONITOR, "?show=", choice.word(), if wanted.is_empty() { "" } else { "&q=" }, &crate::web::form::percent_encode(&wanted)].concat())
                                    aria-current=[(choice == showing).then_some("page")] {
                                    (ui.t(choice.text()))
                                }
                            }
                        }
                    }
                }
            }
            @if listed.is_empty() {
                p { (ui.t(Text::MonitorNoMatch)) }
            }
            ul.monitor-list {
                @for monitor in &listed {
                    (monitor_card(&ui, at, monitor, &seen(monitor)))
                }
            }
        }
        @if !beats.is_empty() {
            (crate::web::ui::section(&ui, "monitor-heartbeats", Text::MonitorHeartbeatsHeading, None, html! {
                ul.monitor-list {
                    @for beat in &beats {
                        li.monitor-card {
                            p.monitor-name {
                                (light(&ui, beat.last_ping_at.map(|_| !beat.late)))
                                (' ') strong { (beat.name) }
                            }
                            p.monitor-seen {
                                @match beat.last_ping_at {
                                    Some(ping) => { (ui.t(Text::MonitorLastPing)) (' ') (ago(&ui, at, ping)) }
                                    None => (ui.t(Text::MonitorNoPingYet)),
                                }
                            }
                        }
                    }
                }
            }))
        }
        p.monitor-links {
            a href=(ADMIN_UPTIME) { (ui.t(Text::MonitorChangeLink)) }
            (' ') ("·") (' ')
            a href=(STATUS) { (ui.t(Text::MonitorStatusPageLink)) }
        }
    };
    page(&ui, Text::MonitorTitle, false, main)
}

fn monitor_card(ui: &Ui, at: i64, monitor: &Monitor, seen: &Seen) -> Markup {
    html! {
        li.monitor-card.monitor-down[monitor.up == Some(false)] {
            div.monitor-head {
                p.monitor-name {
                    (state_light(ui, monitor)) (' ')
                    a href=([ADMIN_MONITOR_ITEM, "?address=", &crate::web::form::percent_encode(&monitor.address)].concat()) { strong { (monitor.name) } }
                }
                p.monitor-address { code { (monitor.address) } }
            }
            p.monitor-seen {
                @if monitor.skip {
                    (ui.t(Text::MonitorSkipped))
                } @else {
                    @match seen.last_at {
                        Some(last) => {
                            (ui.t(Text::MonitorLastChecked)) (' ') (ago(ui, at, last))
                            @if let Some(ms) = monitor.last_ms {
                                (',') (' ') (ui.t_with(Text::MonitorAnsweredIn, &ms.to_string()))
                            }
                        }
                        None => (ui.t(Text::MonitorNotYet)),
                    }
                    @if let Some(since) = monitor.since {
                        @let words = if monitor.up == Some(false) { Text::MonitorDownFor } else { Text::MonitorUpFor };
                        (';') (' ') (ui.t_with(words, &uptime::duration_words(at - since)))
                    }
                }
            }
            (beat_bar(ui, seen.beats))
            (spark(seen.slots, at))
            dl.monitor-numbers {
                div { dt { (ui.t(Text::UptimeDayWord)) } dd { (percent_of(monitor.day_counts)) } }
                div { dt { (ui.t(Text::UptimeMonthWord)) } dd { (percent_of(monitor.month_counts)) } }
                @if let Some(ms) = uptime::day_average(seen.slots).or(monitor.average_ms) {
                    div { dt { (ui.t(Text::UptimeAverageWord)) } dd { (ms) (ui.t(Text::UptimeMsWord)) } }
                }
            }
            (strip(ui, &monitor.days))
        }
    }
}

/// `GET /admin/monitor/item?address=…`: one monitor, as Uptime Kuma's
/// detail page (K§7.3): its numbers, a bigger response line, the heartbeat
/// bar, and when it went up or down over the checks kept (two days).
pub async fn detail(_who: AdminSession, context: Context) -> Response {
    let Some(address) = context.query.get("address").map(str::to_string) else {
        return redirect(ADMIN_MONITOR);
    };
    let at = now();
    let wanted = address.clone();
    let found = context
        .state
        .db
        .read(move |db| {
            let monitor = uptime::monitors(db, at)?
                .into_iter()
                .find(|m| m.address == wanted);
            Ok((
                monitor,
                uptime::recent_beats(db)?
                    .into_iter()
                    .find(|(a, _)| *a == wanted)
                    .map(|(_, beats)| beats)
                    .unwrap_or_default(),
                uptime::day_slots(db, &wanted, at)?,
                uptime::changes(db, &wanted)?,
                crate::alerts::list(db)?,
                crate::alerts::monitors::chosen_places(db, &wanted)?,
                crate::alerts::monitors::only_chosen(db, &wanted)?,
            ))
        })
        .await;
    let (monitor, beats, slots, changes, places, chosen, only) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let Some(monitor) = monitor else {
        return redirect(ADMIN_MONITOR);
    };
    let ui = Ui::current();
    let notice_line = match context.query.get("notice") {
        Some("alerts-saved") => Some((NoticeKind::Done, Text::MonitorAlertsSavedNotice)),
        Some("alerts-refused") => Some((NoticeKind::Important, Text::MonitorAlertsRefusedNotice)),
        Some("alerts-none") => Some((NoticeKind::Important, Text::MonitorAlertsNoneNotice)),
        _ => None,
    };
    let main = html! {
        p { a href=(ADMIN_MONITOR) { (ui.t(Text::MonitorBackLink)) } }
        (crate::web::ui::page_head(&ui, &monitor.name, crate::web::ui::PageHead::lead(monitor.address.clone())))
        @if let Some((kind, text)) = notice_line {
            (notice(&ui, kind, text))
        }
        div.monitor-detail {
            p.monitor-name { (state_light(&ui, &monitor)) }
            @if let Some(since) = monitor.since {
                @let words = if monitor.up == Some(false) { Text::MonitorDownFor } else { Text::MonitorUpFor };
                p { (ui.t_with(words, &uptime::duration_words(at - since))) }
            }
            dl.monitor-numbers {
                div { dt { (ui.t(Text::UptimeDayWord)) } dd { (percent_of(monitor.day_counts)) } }
                div { dt { (ui.t(Text::UptimeMonthWord)) } dd { (percent_of(monitor.month_counts)) } }
                @if let Some(ms) = monitor.last_ms {
                    div { dt { (ui.t(Text::MonitorNowWord)) } dd { (ms) (ui.t(Text::UptimeMsWord)) } }
                }
                @if let Some(ms) = uptime::day_average(&slots) {
                    div { dt { (ui.t(Text::UptimeAverageWord)) } dd { (ms) (ui.t(Text::UptimeMsWord)) } }
                }
            }
            (beat_bar(&ui, &beats))
            (crate::web::ui::section(&ui, "monitor-response", Text::MonitorResponseHeading, None, html! {
                div.monitor-spark-big { (spark(&slots, at)) }
            }))
            (strip(&ui, &monitor.days))
            (crate::web::ui::section(&ui, "monitor-changes", Text::MonitorChangesHeading, None, html! {
                @if changes.is_empty() {
                    p { (ui.t(Text::MonitorNotYet)) }
                } @else {
                    ol.monitor-changes {
                        @for change in &changes {
                            li {
                                (light(&ui, Some(change.up))) (' ')
                                @let when = Moment::in_zone(change.at, &ui.time_zone);
                                time datetime=(when.machine) { (when.shown) }
                            }
                        }
                    }
                }
            }))
            (alerts_form(&ui, &monitor.address, &places, &chosen, only))
            p { a href=([ADMIN_UPTIME_CHECK, "?address=", &crate::web::form::percent_encode(&monitor.address)].concat()) { (ui.t(Text::MonitorChangeLink)) } }
        }
    };
    crate::web::ui::page_titled(&ui, &monitor.name, false, main)
}

/// Which places hear this monitor (U3): every place that takes app alerts,
/// or the ones ticked.
fn alerts_form(
    ui: &Ui,
    address: &str,
    places: &[crate::alerts::Saved],
    chosen: &[i64],
    only: bool,
) -> Markup {
    let app_kind = crate::events::EventKind::AppDown.key();
    crate::web::ui::section(
        ui,
        "monitor-alerts",
        Text::MonitorAlertsHeading,
        Some(html! { p.hint { (ui.t(Text::MonitorAlertsHint)) } }),
        html! {
            @if places.is_empty() {
                p { (ui.t(Text::MonitorAlertsNoPlaces)) }
            } @else {
                form method="post" action=(ADMIN_MONITOR_ALERTS) {
                    (hidden_field("address", address))
                    @if only && chosen.is_empty() {
                        (notice(ui, NoticeKind::Important, Text::MonitorAlertsNobody))
                    } @else if !places.iter().any(|place| place.kinds.iter().any(|kind| kind == app_kind)) {
                        // Nothing takes app alerts: say so, rather than let
                        // "every place" sound like everyone.
                        (notice(ui, NoticeKind::Important, Text::MonitorAlertsNoAppPlaces))
                    }
                    fieldset.field {
                        legend.label { (ui.t(Text::MonitorAlertsLegend)) }
                        div.choices {
                            div.choice {
                                input type="radio" id="alerts-who-all" name="who" value="all" checked[!only];
                                label for="alerts-who-all" { (ui.t(Text::MonitorAlertsEveryone)) }
                            }
                            div.choice {
                                input type="radio" id="alerts-who-chosen" name="who" value="chosen" checked[only];
                                label for="alerts-who-chosen" { (ui.t(Text::MonitorAlertsChosen)) }
                            }
                            // The places belong to "only the places I tick". One
                            // that doesn't take app alerts can't be ticked: it
                            // would hear nothing.
                            div.choices.choices-nested {
                                @for place in places {
                                    @let id = format!("alerts-place-{}", place.id);
                                    @let takes = place.kinds.iter().any(|kind| kind == app_kind);
                                    div.choice {
                                        input type="checkbox" id=(id) name="place" value=(place.id) checked[takes && chosen.contains(&place.id)] disabled[!takes];
                                        label for=(id) {
                                            (place.service) (' ') ("·") (' ') (place.shown)
                                            @if !takes {
                                                (' ') ('(') (ui.t(Text::MonitorAlertsNoApp)) (')')
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    (submit_button(ui, Text::MonitorAlertsSave))
                }
            }
            p.hint { (ui.t(Text::MonitorAlertsLostHint)) }
            p { a href=(ADMIN_ALERTS_PAGE) { (ui.t(Text::MonitorAlertsLink)) } }
        },
    )
}

/// `POST /admin/monitor/alerts`: which places hear one monitor (two-step,
/// logged). A place that no longer exists, or "only the places I tick" with
/// none ticked, is refused whole with a notice; a place id that isn't a number
/// is a 400. "Every place" clears the choice.
pub async fn save_alerts(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let address = answer(&answers, "address").to_string();
    let mut places: Vec<i64> = Vec::new();
    if answer(&answers, "who") == "chosen" {
        for word in answers.all("place") {
            match word.parse::<i64>() {
                Ok(id) if id > 0 => places.push(id),
                _ => return axum::http::StatusCode::BAD_REQUEST.into_response(),
            }
        }
    }
    places.sort_unstable();
    places.dedup();
    let for_back = address.clone();
    let back = |words: &str| {
        redirect(
            &[
                ADMIN_MONITOR_ITEM,
                "?address=",
                &crate::web::form::percent_encode(&for_back),
                "&notice=",
                words,
            ]
            .concat(),
        )
    };
    // "Only the places I tick" with none ticked would silently mean every
    // place: refused instead.
    if answer(&answers, "who") == "chosen" && places.is_empty() {
        return back("alerts-none");
    }
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let words = match crate::alerts::monitors::save(&transaction, &address, &places)? {
                crate::alerts::monitors::Saved::NoMonitor => return Ok(Err(false)),
                crate::alerts::monitors::Saved::NoPlace => return Ok(Err(true)),
                crate::alerts::monitors::Saved::Unchanged => None,
                crate::alerts::monitors::Saved::Changed(words) => Some(words),
            };
            if let Some(words) = words {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some(("", &words)),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(Ok(address))
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        // No such monitor: back to the list.
        Ok(Err(false)) => redirect(ADMIN_MONITOR),
        // A place that doesn't exist.
        Ok(Err(true)) => back("alerts-refused"),
        Ok(Ok(address)) => redirect(
            &[
                ADMIN_MONITOR_ITEM,
                "?address=",
                &crate::web::form::percent_encode(&address),
                "&notice=alerts-saved",
            ]
            .concat(),
        ),
    }
}

/// `POST /admin/monitor/check`: one round now, as the minute loop does it,
/// in the background (closing the page doesn't stop it). One at a time, and
/// at least [`CHECK_NOW_GAP`] seconds after the last one ended; rounds never
/// overlap the minute loop's either ([`uptime::check_all`] takes turns).
pub async fn check_now(_who: AdminSession, posted: Posted) -> Response {
    let state = posted.context.state.clone();
    if RUNNING.swap(true, Ordering::AcqRel) {
        return redirect(&[ADMIN_MONITOR, "?notice=wait"].concat());
    }
    let last = LAST_BY_HAND.load(Ordering::Acquire);
    let at = now();
    // A clock set back counts as long enough ago.
    if at >= last && at - last < CHECK_NOW_GAP {
        RUNNING.store(false, Ordering::Release);
        return redirect(&[ADMIN_MONITOR, "?notice=wait"].concat());
    }
    tokio::spawn(async move {
        let online = state
            .caddy
            .settings()
            .await
            .ok()
            .and_then(|settings| settings.domain)
            .is_some();
        uptime::check_all(&state.db, online, now()).await;
        LAST_BY_HAND.store(now(), Ordering::Release);
        RUNNING.store(false, Ordering::Release);
    });
    redirect(&[ADMIN_MONITOR, "?notice=checking"].concat())
}
