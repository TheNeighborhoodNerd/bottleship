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
    ADMIN_ALERTS_PAGE, ADMIN_MONITOR, ADMIN_MONITOR_ALERTS, ADMIN_MONITOR_BULK,
    ADMIN_MONITOR_CHECK, ADMIN_MONITOR_DELETE, ADMIN_MONITOR_GROUP, ADMIN_MONITOR_ITEM,
    ADMIN_MONITOR_ORGANISE, ADMIN_MONITOR_PAUSE, ADMIN_UPTIME, ADMIN_UPTIME_CHECK,
    ADMIN_UPTIME_NEW, STATUS, answer, redirect, server_error,
};
use crate::web::pages::pulse;
use crate::web::pages::uptime_actions::Own;
use crate::web::pages::uptime_pages::{light, percent_of, strip};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page, secondary_button, submit_button};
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
    /// Its last checks, oldest first (the heartbeat bar).
    beats: &'a [Beat],
    /// Its usual answer time over the last day, once there are enough answers.
    usual: Option<i64>,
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
    if monitor.maintenance {
        crate::web::pages::uptime_pages::monitor_light(ui, monitor)
    } else if monitor.skip {
        html! { span.status-light.status-unknown { (ui.t(Showing::Paused.text())) } }
    } else if monitor.pending {
        html! { span.status-light.status-pending { (ui.t(Text::MonitorPending)) } }
    } else {
        light(ui, monitor.up)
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
        Some("deleted") => Some((NoticeKind::Done, Text::MonitorDeletedNotice)),
        Some("label-deleted") => Some((NoticeKind::Done, Text::MonitorLabelDeletedNotice)),
        Some("wait") => Some((NoticeKind::Important, Text::MonitorWaitNotice)),
        Some("bulk-none") => Some((NoticeKind::Important, Text::MonitorBulkNoneNotice)),
        Some("bulk-paused") => Some((NoticeKind::Done, Text::MonitorBulkPausedNotice)),
        Some("bulk-resumed") => Some((NoticeKind::Done, Text::MonitorBulkResumedNotice)),
        Some("bulk-deleted") => Some((NoticeKind::Done, Text::MonitorBulkDeletedNotice)),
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
                uptime::pulse::usual_times(db, at)?,
                uptime::groups::groups(db)?,
                uptime::groups::tags(db)?,
                uptime::groups::memberships(db)?,
            ))
        })
        .await;
    let (mut monitors, last, beats, recent, usual, groups, tags, members) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let seen = |monitor: &Monitor| Seen {
        beats: recent
            .iter()
            .find(|(address, _)| *address == monitor.address)
            .map_or(&[][..], |(_, beats)| beats.as_slice()),
        usual: usual.get(&monitor.address).copied(),
    };
    // Down first, paused last, then by name (K§7.2).
    monitors.sort_by_key(|m| (m.skip, m.up != Some(false), m.name.to_lowercase()));
    let selected = context.query.get("address").filter(|a| !a.is_empty());
    let opened = match selected {
        Some(address) => match pane(&context, address, at).await {
            Ok(Some(markup)) => Some(markup),
            Ok(None) => return crate::web::pages::not_found::missing(&context).await,
            Err(response) => return *response,
        },
        None => None,
    };
    let showing = Showing::parse(context.query.get("show").unwrap_or("all"));
    let wanted = context.query.get("q").unwrap_or("").trim().to_lowercase();
    let tag_filter: Option<i64> = context
        .query
        .get("tag")
        .and_then(|word| word.parse().ok())
        .filter(|id| tags.iter().any(|tag| tag.id == *id));
    let no_labels = uptime::groups::Membership::default();
    let labels = |monitor: &Monitor| members.get(&monitor.address).unwrap_or(&no_labels);
    // What opening a check or changing a filter keeps.
    let mut tail = format!("&show={}", showing.word());
    if !wanted.is_empty() {
        tail.push_str(&["&q=", &crate::web::form::percent_encode(&wanted)].concat());
    }
    if let Some(id) = tag_filter {
        tail.push_str(&format!("&tag={id}"));
    }
    let listed: Vec<&Monitor> = monitors
        .iter()
        .filter(|m| showing.keeps(m))
        .filter(|m| tag_filter.is_none_or(|id| labels(m).tags.contains(&id)))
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
    // Everything over the last hour, one line: checks that are paused are left out.
    let everything = {
        let live: Vec<&[Beat]> = monitors
            .iter()
            .filter(|monitor| !monitor.skip)
            .map(|monitor| seen(monitor).beats)
            .collect();
        uptime::pulse::overall(&live, at, 60)
    };
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::MonitorTitle), crate::web::ui::PageHead::lead(ui.t(Text::MonitorIntro))))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        // S6: a change of state is said here once, politely (monitor.js).
        p.visually-hidden #monitor-said aria-live="polite" {}
        // The words monitor.js needs, already in the person's language.
        div.monitor-split.has-selection[opened.is_some()]
            data-close=(ui.t(Text::MonitorCloseOpened))
            data-own-page=(ui.t(Text::MonitorOwnPage))
            data-said-down=(ui.t(Text::MonitorSaidDown))
            data-said-up=(ui.t(Text::MonitorSaidUp))
            data-said-open=(ui.t(Text::MonitorSaidOpened)) {
            @if !monitors.is_empty() {
                div.monitor-side {
            div.monitor-tools {
                form.monitor-find method="get" action=(ADMIN_MONITOR) role="search" {
                    label.visually-hidden for="monitor-q" { (ui.t(Text::MonitorSearchLabel)) }
                    input.text-input #monitor-q type="search" name="q" value=(wanted) placeholder=(ui.t(Text::MonitorSearchLabel));
                    input type="hidden" name="show" value=(showing.word());
                    @if let Some(id) = tag_filter { input type="hidden" name="tag" value=(id); }
                    button.button.button-secondary type="submit" { (ui.t(Text::MonitorSearchButton)) }
                }
                nav.net-filters aria-label=(ui.t(Text::MonitorFiltersLabel)) {
                    ul {
                        @for choice in [Showing::All, Showing::Up, Showing::Down, Showing::Paused] {
                            li {
                                a href=([ADMIN_MONITOR, "?show=", choice.word(), if wanted.is_empty() { "" } else { "&q=" }, &crate::web::form::percent_encode(&wanted), &tag_filter.map(|id| format!("&tag={id}")).unwrap_or_default()].concat())
                                    aria-current=[(choice == showing).then_some("page")] {
                                    (ui.t(choice.text()))
                                }
                            }
                        }
                    }
                }
                @if !tags.is_empty() {
                    nav.net-filters aria-label=(ui.t(Text::MonitorTagsLabel)) {
                        ul {
                            li {
                                a href=([ADMIN_MONITOR, "?show=", showing.word(), if wanted.is_empty() { "" } else { "&q=" }, &crate::web::form::percent_encode(&wanted)].concat())
                                    aria-current=[tag_filter.is_none().then_some("page")] {
                                    (ui.t(Text::MonitorAllTags))
                                }
                            }
                            @for tag in &tags {
                                li {
                                    a href=([ADMIN_MONITOR, "?show=", showing.word(), if wanted.is_empty() { "" } else { "&q=" }, &crate::web::form::percent_encode(&wanted), "&tag=", &tag.id.to_string()].concat())
                                        class=(tag_class(tag))
                                        aria-current=[(tag_filter == Some(tag.id)).then_some("page")] {
                                        (tag.name)
                                    }
                                }
                            }
                        }
                    }
                }
            }
            @if listed.is_empty() {
                p { (ui.t(Text::MonitorNoMatch)) }
            }
            form.monitor-bulk method="post" action=(ADMIN_MONITOR_BULK) {
            @if !listed.is_empty() {
                p.monitor-bulk-bar {
                    button.button.button-secondary type="submit" name="do" value="pause" { (ui.t(Text::MonitorBulkPause)) }
                    button.button.button-secondary type="submit" name="do" value="resume" { (ui.t(Text::MonitorBulkResume)) }
                    button.button.button-secondary type="submit" name="do" value="delete" { (ui.t(Text::MonitorBulkDelete)) }
                }
            }
            ul.monitor-rows {
                @for group in &groups {
                    @let inside: Vec<&&Monitor> = listed.iter().filter(|m| labels(m).group == Some(group.id)).collect();
                    @if !inside.is_empty() {
                        @let states: Vec<Option<bool>> = monitors.iter().filter(|m| labels(m).group == Some(group.id)).map(|m| m.up).collect();
                        li.monitor-group {
                            p.monitor-group-head {
                                (light(&ui, if states.iter().all(Option::is_none) { None } else { Some(!uptime::groups::is_down(&states)) }))
                                (' ') strong { (group.name) }
                            }
                            ul.monitor-rows {
                                @for monitor in inside {
                                    (monitor_row(&ui, at, monitor, &seen(monitor), selected, &tail, &chips(&tags, labels(monitor))))
                                }
                            }
                        }
                    }
                }
                @for monitor in listed.iter().filter(|m| labels(m).group.is_none_or(|id| !groups.iter().any(|g| g.id == id))) {
                    (monitor_row(&ui, at, monitor, &seen(monitor), selected, &tail, &chips(&tags, labels(monitor))))
                }
            }
            }
                }
            }
            div.monitor-pane.lit {
                @if let Some(opened) = &opened {
                    p.monitor-back { a href=(ADMIN_MONITOR) { (ui.t(Text::MonitorBackLink)) } }
                    (opened)
                } @else {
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

                    @if !monitors.is_empty() {
                        (pulse::overall_line(&ui, &everything, at))
                    }
                    @if !groups.is_empty() || !tags.is_empty() {
                        (crate::web::ui::section(&ui, "monitor-labels", Text::MonitorManageHeading, None, html! {
                            ul.monitor-label-list {
                                @for group in &groups {
                                    li {
                                        strong { (group.name) }
                                        form method="post" action=(ADMIN_MONITOR_ORGANISE) {
                                            (hidden_field("group", &group.id.to_string()))
                                            button.button.button-secondary type="submit" aria-label=(ui.t_with(Text::MonitorDeleteGroupNamed, &group.name)) { (ui.t(Text::MonitorDelete)) }
                                        }
                                    }
                                }
                                @for tag in &tags {
                                    li {
                                        span class=(tag_class(tag)) { (tag.name) }
                                        form method="post" action=(ADMIN_MONITOR_ORGANISE) {
                                            (hidden_field("tag", &tag.id.to_string()))
                                            button.button.button-secondary type="submit" aria-label=(ui.t_with(Text::MonitorDeleteTagNamed, &tag.name)) { (ui.t(Text::MonitorDelete)) }
                                        }
                                    }
                                }
                            }
                        }))
                    }
        @if monitors.is_empty() && beats.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::UptimeNone, Text::UptimeNoneHow, Some(crate::web::pages::common::ADMIN_DASHBOARDS)))
        }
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
            (crate::web::pages::uptime_maintenance::link(&ui))
            (' ') ("·") (' ')
            a href=(STATUS) { (ui.t(Text::MonitorStatusPageLink)) }
        }
        script src=(crate::web::assets::MONITOR_SCRIPT_PATH) defer {}
    };
    page(&ui, Text::MonitorTitle, false, main)
}

/// The open check's group and tags: a group to pick, tags to tick, and a
/// new group or tag to make on the spot.
fn labels_form(
    ui: &Ui,
    address: &str,
    groups: &[uptime::groups::Group],
    tags: &[uptime::groups::Tag],
    labels: &uptime::groups::Membership,
) -> Markup {
    html! {
        details.monitor-labels {
            summary { (ui.t(Text::MonitorGroupLegend)) }
            form method="post" action=(ADMIN_MONITOR_GROUP) {
                (hidden_field("address", address))
                div.field {
                    label.label for="label-group" { (ui.t(Text::MonitorGroupWord)) }
                    select.text-input #label-group name="group" {
                        option value="" selected[labels.group.is_none()] { (ui.t(Text::MonitorGroupNone)) }
                        @for group in groups {
                            option value=(group.id) selected[labels.group == Some(group.id)] { (group.name) }
                        }
                    }
                }
                @if !tags.is_empty() {
                    fieldset.field {
                        legend.label { (ui.t(Text::MonitorTagsWord)) }
                        div.choices {
                            @for tag in tags {
                                @let id = format!("label-tag-{}", tag.id);
                                div.choice {
                                    input type="checkbox" id=(id) name="tag" value=(tag.id) checked[labels.tags.contains(&tag.id)];
                                    label for=(id) { span class=(tag_class(tag)) { (tag.name) } }
                                }
                            }
                        }
                    }
                }
                div.field {
                    label.label for="label-new-group" { (ui.t(Text::MonitorNewGroup)) }
                    input.text-input #label-new-group type="text" name="new_group" maxlength=(uptime::groups::MOST_NAME_CHARS);
                }
                div.field {
                    label.label for="label-new-tag" { (ui.t(Text::MonitorNewTag)) }
                    input.text-input #label-new-tag type="text" name="new_tag" maxlength=(uptime::groups::MOST_NAME_CHARS);
                }
                div.field {
                    label.label for="label-new-colour" { (ui.t(Text::MonitorTagColour)) }
                    select.text-input #label-new-colour name="new_tag_colour" {
                        @for colour in uptime::groups::COLOURS { option value=(colour) { (colour) } }
                    }
                }
                (submit_button(ui, Text::MonitorSaveLabels))
            }
        }
    }
}

/// Pause or Resume, Edit, Clone and Delete for the open check. Clone and
/// Delete are only for checks made here; an app's or a site's is paused.
fn actions(ui: &Ui, monitor: &Monitor, own: Own) -> Markup {
    let address = crate::web::form::percent_encode(&monitor.address);
    let kind = match own {
        Own::Web(_) => Some("web"),
        Own::Port(_) if monitor.address.starts_with("dns://") => Some("dns"),
        Own::Port(_) if monitor.address.starts_with("ping://") => Some("ping"),
        Own::Port(_) => Some("tcp"),
        Own::Borrowed => None,
    };
    html! {
        div.monitor-actions role="group" aria-label=(ui.t(Text::MonitorActionsLabel)) {
            form method="post" action=(ADMIN_MONITOR_PAUSE) {
                (hidden_field("address", &monitor.address))
                (hidden_field("pause", if monitor.skip { "0" } else { "1" }))
                (secondary_button(ui, if monitor.skip { Text::MonitorResume } else { Text::MonitorPause }, None))
            }
            a.button.button-secondary href=([ADMIN_UPTIME_CHECK, "?address=", &address].concat()) { (ui.t(Text::MonitorEdit)) }
            @if let Some(kind) = kind {
                a.button.button-secondary href=([ADMIN_UPTIME_NEW, "?kind=", kind, "&name=", &crate::web::form::percent_encode(&monitor.name)].concat()) { (ui.t(Text::MonitorClone)) }
                a.button.button-secondary href=([ADMIN_MONITOR_DELETE, "?address=", &address].concat()) { (ui.t(Text::MonitorDelete)) }
            }
        }
    }
}

/// One check in the list on the left: its light and word, name, how much of
/// the last day it answered, and its small pulse line. Opening it keeps the
/// search and filter (task 3 of #521).
fn monitor_row(
    ui: &Ui,
    at: i64,
    monitor: &Monitor,
    seen: &Seen,
    open: Option<&str>,
    tail: &str,
    tags: &[&uptime::groups::Tag],
) -> Markup {
    let link = [
        ADMIN_MONITOR,
        "?address=",
        &crate::web::form::percent_encode(&monitor.address),
        tail,
    ]
    .concat();
    let here = open == Some(monitor.address.as_str());
    let items = uptime::pulse::items(seen.beats, seen.usual);
    html! {
        li.monitor-row.monitor-down[monitor.up == Some(false)] data-checks=(checks_word(&items)) {
            label.monitor-tick {
                input type="checkbox" name="address" value=(monitor.address);
                span.visually-hidden { (ui.t(Text::MonitorTickLabel)) (' ') (monitor.name) }
            }
            a.monitor-row-link.lit href=(link) aria-current=[here.then_some("page")] {
                span.monitor-row-top {
                    (state_light(ui, monitor)) (' ')
                    strong.monitor-row-name { (monitor.name) }
                    span.monitor-row-day {
                        @if !monitor.skip { (percent_of(monitor.day_counts)) }
                    }
                }
                @if !tags.is_empty() {
                    span.monitor-row-tags {
                        @for tag in tags { span class=(tag_class(tag)) { (tag.name) } }
                    }
                }
                (pulse::line(ui, &items, monitor.skip, at))
            }
        }
    }
}

/// A check's last results as one letter each, oldest first, for the live
/// trace in monitor.js (S2): `s` answered, `w` answered slowly, `b` missed
/// once and trying again, `f` down. A capital comes after a gap.
fn checks_word(items: &[uptime::pulse::Item]) -> String {
    use uptime::pulse::{Item, Mark};
    let mut after_gap = false;
    let mut word = String::new();
    for item in items {
        match item {
            Item::Gap { .. } => after_gap = true,
            Item::Beat { mark, .. } => {
                let letter = match mark {
                    Mark::Spike => 's',
                    Mark::Slow => 'w',
                    Mark::Bump => 'b',
                    Mark::Flat => 'f',
                };
                word.push(if after_gap {
                    letter.to_ascii_uppercase()
                } else {
                    letter
                });
                after_gap = false;
            }
        }
    }
    word
}

/// The tags a check has, in the list's order.
fn chips<'a>(
    tags: &'a [uptime::groups::Tag],
    labels: &uptime::groups::Membership,
) -> Vec<&'a uptime::groups::Tag> {
    tags.iter()
        .filter(|tag| labels.tags.contains(&tag.id))
        .collect()
}

/// The class that gives a tag its theme colour: only the known names.
fn tag_class(tag: &uptime::groups::Tag) -> String {
    let colour = if uptime::groups::COLOURS.contains(&tag.colour.as_str()) {
        tag.colour.as_str()
    } else {
        "blue"
    };
    uptime::words::tag_classes(colour)
}

/// `GET /admin/monitor/item?address=…`: the monitor page with that check
/// opened on the right. The older link keeps working (task 3 of #521).
pub async fn detail(who: AdminSession, context: Context) -> Response {
    if context.query.get("address").is_none() {
        return redirect(ADMIN_MONITOR);
    }
    show(who, context).await
}

/// One monitor, as Uptime Kuma's detail page (K§7.3): its numbers, a
/// bigger response line, the heartbeat bar, and when it went up or down
/// over the checks kept (a week). `Ok(None)`: there is no such check.
async fn pane(context: &Context, address: &str, at: i64) -> Result<Option<Markup>, Box<Response>> {
    let wanted = address.to_string();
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
                uptime::pulse::measure(&uptime::day_beats(db, &wanted, at)?, at, 24 * 60 * 60),
                uptime::pulse::usual_times(db, at)?.get(&wanted).copied(),
                uptime::changes(db, &wanted)?,
                uptime::last_checks(db)?
                    .into_iter()
                    .find(|(a, _)| *a == wanted)
                    .map(|(_, at)| at),
                crate::alerts::list(db)?,
                crate::alerts::monitors::chosen_places(db, &wanted)?,
                crate::alerts::monitors::only_chosen(db, &wanted)?,
                crate::web::pages::uptime_actions::owner(db, &wanted)?,
                uptime::groups::groups(db)?,
                uptime::groups::tags(db)?,
                uptime::groups::memberships(db)?
                    .remove(&wanted)
                    .unwrap_or_default(),
            ))
        })
        .await;
    let (
        monitor,
        beats,
        slots,
        measured,
        usual,
        changes,
        last_at,
        places,
        chosen,
        only,
        own,
        groups,
        tags,
        labels,
    ) = match found {
        Ok(found) => found,
        Err(error) => {
            return Err(Box::new(server_error(crate::auth::AuthError::Db(error))));
        }
    };
    let Some(monitor) = monitor else {
        return Ok(None);
    };
    let ui = Ui::current();
    let notice_line = match context.query.get("notice") {
        Some("alerts-saved") => Some((NoticeKind::Done, Text::MonitorAlertsSavedNotice)),
        Some("alerts-refused") => Some((NoticeKind::Important, Text::MonitorAlertsRefusedNotice)),
        Some("alerts-none") => Some((NoticeKind::Important, Text::MonitorAlertsNoneNotice)),
        Some("paused") => Some((NoticeKind::Done, Text::MonitorPausedNotice)),
        Some("resumed") => Some((NoticeKind::Done, Text::MonitorResumedNotice)),
        Some("keep") => Some((NoticeKind::Important, Text::MonitorKeepNotice)),
        Some("organised") => Some((NoticeKind::Done, Text::MonitorOrganisedNotice)),
        Some("group-refused") => Some((NoticeKind::Important, Text::MonitorGroupRefusedNotice)),
        Some("tag-refused") => Some((NoticeKind::Important, Text::MonitorTagRefusedNotice)),
        _ => None,
    };
    Ok(Some(html! {
        div.monitor-detail {
            h2.monitor-pane-title { (monitor.name) }
            @let items = uptime::pulse::items(&beats, usual);
            (pulse::line(&ui, &items, monitor.skip, at))
            (pulse::bars(&ui, &items))
            p.monitor-address { code { (monitor.address) } }
            (actions(&ui, &monitor, own))
            @if let Some(last) = last_at {
                p.monitor-seen { (ui.t(Text::MonitorLastChecked)) (' ') (ago(&ui, at, last)) }
            }
            @if let Some((kind, text)) = notice_line {
                (notice(&ui, kind, text))
            }
            p.monitor-name { (state_light(&ui, &monitor)) }
            @if let Some(since) = monitor.since {
                @let words = if monitor.up == Some(false) { Text::MonitorDownFor } else { Text::MonitorUpFor };
                p { (ui.t_with(words, &uptime::duration_words(at - since))) }
            }
            dl.monitor-numbers {
                div { dt { (ui.t(Text::UptimeDayWord)) } dd { (percent_of(monitor.day_counts)) } }
                div { dt { (ui.t(Text::UptimeMonthWord)) } dd { (percent_of(monitor.month_counts)) } }
                div { dt { (ui.t(Text::UptimeQuarterWord)) } dd { (percent_of(monitor.quarter_counts)) } }
                @if monitor.day_counts.1 > 0 {
                    div { dt { (ui.t(Text::MonitorTimeUpWord)) } dd { (uptime::duration_words(measured.up_seconds)) } }
                    div { dt { (ui.t(Text::MonitorTimeDownWord)) } dd { (uptime::duration_words(measured.down_seconds)) } }
                    div { dt { (ui.t(Text::MonitorMissedWord)) } dd { (measured.missed) } }
                }
                @if let Some(ms) = monitor.last_ms {
                    div { dt { (ui.t(Text::MonitorNowWord)) } dd { (ms) (ui.t(Text::UptimeMsWord)) } }
                }
                @if let Some(ms) = uptime::day_average(&slots) {
                    div { dt { (ui.t(Text::UptimeAverageWord)) } dd { (ms) (ui.t(Text::UptimeMsWord)) } }
                }
            }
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
            (labels_form(&ui, &monitor.address, &groups, &tags, &labels))
            (alerts_form(&ui, &monitor.address, &places, &chosen, only))
            p { a href=([ADMIN_UPTIME_CHECK, "?address=", &crate::web::form::percent_encode(&monitor.address)].concat()) { (ui.t(Text::MonitorChangeLink)) } }
        }
    }))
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
