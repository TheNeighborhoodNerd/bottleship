//! Status, Heartbeats (0.0.5): every heartbeat in one list, and one
//! heartbeat's page with how to ping it and its ping log (study fnd_6 to
//! fnd_8). Making and removing a heartbeat stay where they were (Settings,
//! Status checks), two-step and logged.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::uptime::heartbeats::{self, Heartbeat, Signal};
use crate::web::clock::Moment;
use crate::web::pages::common::{
    ADMIN_STATUS_HEARTBEAT, ADMIN_STATUS_HEARTBEATS, ADMIN_UPTIME_HEARTBEAT_EDIT,
    ADMIN_UPTIME_HEARTBEAT_PAUSE, ADMIN_UPTIME_HEARTBEAT_REMOVE, server_error,
};
use crate::web::pages::monitor::{ago, status_tabs};
use crate::web::pages::uptime_pages::HEARTBEAT_NEW;
use crate::web::pieces::chips::{self, State};
use crate::web::pieces::list::{self, Bar, Column, Page, Search, View};
use crate::web::pieces::tabs::Choice;
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page, secondary_button, submit_button};
use crate::web::{Context, now};

/// The columns a person can show; the name is always shown.
const OWN_COLUMNS: [&str; 5] = ["state", "every", "grace", "last", "took"];

/// Where a heartbeat stands, as the list and its page show it. Late wins
/// over failed, as the alert does: a job that failed and then never came
/// back is late, with the failure as a quiet second line (testbench,
/// 2026-12-18).
fn standing(beat: &Heartbeat) -> (State, Text) {
    if beat.paused {
        (State::Unknown, Text::HeartbeatPaused)
    } else if beat.stuck {
        (State::Problem, Text::HeartbeatStuck)
    } else if beat.late {
        (State::Problem, Text::HeartbeatLate)
    } else if beat.failed {
        (State::Problem, Text::StatusBeatFailed)
    } else if beat.started_at.is_some() {
        (State::Good, Text::StatusBeatRunning)
    } else if beat.last_ping_at.is_some() {
        (State::Good, Text::HeartbeatOnTime)
    } else {
        (State::Unknown, Text::HeartbeatWaiting)
    }
}

/// "Last run failed" under a late heartbeat's state, when its last word
/// was a failure.
fn last_failed(ui: &Ui, beat: &Heartbeat) -> Markup {
    html! {
        @if beat.late && beat.failed {
            span.status-beat-note { (ui.t(Text::StatusBeatLastFailed)) }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Showing {
    All,
    Problem,
    Fine,
}

impl Showing {
    fn parse(word: &str) -> Self {
        match word {
            "problem" => Showing::Problem,
            "fine" => Showing::Fine,
            _ => Showing::All,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Showing::All => "all",
            Showing::Problem => "problem",
            Showing::Fine => "fine",
        }
    }

    fn text(self) -> Text {
        match self {
            Showing::All => Text::StatusBeatsAll,
            Showing::Problem => Text::StatusBeatsProblem,
            Showing::Fine => Text::StatusBeatsFine,
        }
    }

    fn keeps(self, beat: &Heartbeat) -> bool {
        match self {
            Showing::All => true,
            Showing::Problem => !beat.paused && (beat.late || beat.failed || beat.stuck),
            Showing::Fine => beat.paused || (!beat.late && !beat.failed && !beat.stuck),
        }
    }
}

/// The month the history shows, and the grid of weeks around it.
struct Months {
    grid: crate::web::month::Month,
    /// `2026-12`, and the months either side.
    this: String,
    before: String,
    after: String,
    current: bool,
}

impl Months {
    /// The month asked for (`2026-12`), or the one `now` is in.
    fn of(asked: Option<&str>, now: i64, zone: &jiff::tz::TimeZone) -> Self {
        use jiff::ToSpan;
        let today = jiff::Timestamp::from_second(now)
            .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
            .to_zoned_datetime(zone.clone())
            .date();
        let this_month = jiff::civil::date(today.year(), today.month(), 1);
        let wanted = asked
            .and_then(|text| format!("{text}-01").parse::<jiff::civil::Date>().ok())
            .map_or(this_month, |date| {
                jiff::civil::date(date.year(), date.month(), 1)
            });
        // The 12th at noon: inside the month in every zone.
        let middle = wanted
            .checked_add(11.days())
            .ok()
            .and_then(|date| date.at(12, 0, 0, 0).to_zoned_datetime(zone.clone()).ok())
            .map_or(now, |moment| moment.timestamp().as_second());
        let mut grid = crate::web::month::month(middle, zone, &[], true);
        let today_text = today.to_string();
        for day in grid.weeks.iter_mut().flatten() {
            day.today = day.date == today_text;
        }
        let key = |date: jiff::civil::Date| date.to_string()[..7].to_string();
        Months {
            grid,
            this: key(wanted),
            before: wanted.checked_sub(1.month()).map(key).unwrap_or_default(),
            after: wanted.checked_add(1.month()).map(key).unwrap_or_default(),
            current: wanted == this_month,
        }
    }

    /// The first and last day the grid shows (`2026-11-30`, `2027-01-03`).
    fn span(&self) -> (String, String) {
        let first = self.grid.weeks.first().and_then(|week| week.first());
        let last = self.grid.weeks.last().and_then(|week| week.last());
        (
            first.map(|day| day.date.clone()).unwrap_or_default(),
            last.map(|day| day.date.clone()).unwrap_or_default(),
        )
    }
}

/// The history as a month: a cell for each day with what happened on it, and
/// the month's totals. A real table, so a screen reader gets weeks and days.
fn month_view(ui: &Ui, id: i64, months: &Months, days: &[(String, heartbeats::Day)]) -> Markup {
    let on = |date: &str| {
        days.iter()
            .find(|(day, _)| day == date)
            .map(|(_, day)| *day)
    };
    let go = |month: &str| {
        [
            ADMIN_STATUS_HEARTBEAT,
            "?id=",
            &id.to_string(),
            "&month=",
            month,
            "#beat-history",
        ]
        .concat()
    };
    let in_month = |date: &str| date.starts_with(months.this.as_str());
    let mut total = heartbeats::Day::default();
    for (_, day) in days.iter().filter(|(date, _)| in_month(date)) {
        total.ran += day.ran;
        total.failed += day.failed;
        total.late += day.late;
        total.stuck += day.stuck;
        total.timed += day.timed;
        total.run_ms += day.run_ms;
    }
    html! {
        div.cal-bar {
            a.button.button-secondary href=(go(&months.before)) { (ui.t(Text::StatusBeatMonthBefore)) }
            @if !months.current {
                a.button.button-secondary href=([ADMIN_STATUS_HEARTBEAT, "?id=", &id.to_string(), "#beat-history"].concat()) { (ui.t(Text::StatusBeatMonthToday)) }
            }
            a.button.button-secondary href=(go(&months.after)) { (ui.t(Text::StatusBeatMonthAfter)) }
            strong.month-title { (months.grid.title) }
        }
        table.month-grid.cal.beat-month {
            thead { tr { @for head in &months.grid.weekdays { th scope="col" { (head) } } } }
            tbody {
                @for week in &months.grid.weeks {
                    tr {
                        @for cell in week {
                            @let day = on(&cell.date).filter(|_| cell.in_month);
                            td class=(day_class(cell, day.as_ref())) {
                                time datetime=(cell.date) { (cell.number) }
                                @if let Some(day) = day {
                                    ul.month-events {
                                        @if day.failed > 0 { li.beat-bad { (ui.t_with(Text::StatusBeatDayFailed, &day.failed.to_string())) } }
                                        @if day.late > 0 { li.beat-bad { (ui.t_with(Text::StatusBeatDayLate, &day.late.to_string())) } }
                                        @if day.stuck > 0 { li.beat-bad { (ui.t_with(Text::StatusBeatDayStuck, &day.stuck.to_string())) } }
                                        @if day.ran > 0 { li.beat-ok { (ui.t_with(Text::StatusBeatDayRan, &day.ran.to_string())) } }
                                        @if day.timed > 0 { li.beat-note title=(ui.t(Text::StatusBeatDayLongest)) { (run_short(day.longest_ms)) } }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        p.status-scope {
            (ui.t(Text::StatusBeatMonthTotals)
                .replacen("{}", &total.ran.to_string(), 1)
                .replacen("{}", &total.failed.to_string(), 1)
                .replacen("{}", &(total.late + total.stuck).to_string(), 1))
            @if total.timed > 0 {
                (' ') (ui.t_with(Text::StatusBeatMonthAverage, &run_time(total.run_ms / total.timed)))
            }
        }
        p.status-scope { (ui.t_with(Text::StatusBeatHistoryKept, &heartbeats::KEPT_DAYS.to_string())) }
    }
}

/// A run's time in a few characters, for a calendar cell: `45s`, `7m`, `2h5m`.
fn run_short(ms: i64) -> String {
    let seconds = ms / 1000;
    match seconds {
        ..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        _ if seconds % 3600 < 60 => format!("{}h", seconds / 3600),
        _ => format!("{}h{}m", seconds / 3600, seconds % 3600 / 60),
    }
}

/// A day's cell: dimmed outside the month, marked today, and good or
/// problem by what happened on it.
fn day_class(cell: &crate::web::month::Day, day: Option<&heartbeats::Day>) -> String {
    let mut classes = String::from("month-day");
    let marks = [
        (!cell.in_month, "month-out"),
        (cell.today, "month-today"),
        (
            day.is_some_and(heartbeats::Day::problem),
            "beat-day-problem",
        ),
        (day.is_some_and(|day| !day.problem()), "beat-day-fine"),
    ];
    for (on, name) in marks {
        if on {
            classes.push(' ');
            classes.push_str(name);
        }
    }
    classes
}

/// The first line of a ping's text, cut short, for its summary.
fn note_head(note: &str) -> String {
    let line = note.lines().next().unwrap_or_default();
    let mut head: String = line.chars().take(60).collect();
    if line.chars().count() > 60 || note.lines().nth(1).is_some() {
        head.push('\u{2026}');
    }
    head
}

/// How long the last run took, from the newest ping that measured one.
fn took(pings: &[heartbeats::Ping]) -> Option<i64> {
    pings
        .iter()
        .find(|ping| ping.signal != Signal::Started)
        .and_then(|ping| ping.ms)
}

fn run_time(ms: i64) -> String {
    crate::uptime::duration_words(ms / 1000)
}

/// The tags a heartbeat wears, in the colours of the status checks' tags.
fn tag_chips(
    tags: &[crate::uptime::groups::Tag],
    member: Option<&crate::uptime::groups::Membership>,
) -> Markup {
    html! {
        @if let Some(member) = member {
            @for tag in tags.iter().filter(|tag| member.tags.contains(&tag.id)) {
                (' ') span class=(crate::web::pages::monitor::tag_class(tag)) { (tag.name) }
            }
        }
    }
}

/// `GET /admin/status/heartbeats`: every heartbeat, searchable, sortable
/// and paged with the shared list.
pub async fn list(_who: AdminSession, context: Context) -> Response {
    let found = context
        .state
        .db
        .read(|db| {
            let beats = heartbeats::list(db)?;
            let mut with = Vec::with_capacity(beats.len());
            for beat in beats {
                let pings = heartbeats::pings(db, beat.id)?;
                with.push((beat, took(&pings)));
            }
            Ok((
                with,
                crate::uptime::groups::tags(db)?,
                crate::uptime::groups::memberships(db)?,
            ))
        })
        .await;
    let (beats, tags, members) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    // The tag names a heartbeat wears, so a search finds them too.
    let tag_words = |beat: &Heartbeat| -> Vec<String> {
        members
            .get(&heartbeats::address(beat.id))
            .map(|member| {
                tags.iter()
                    .filter(|tag| member.tags.contains(&tag.id))
                    .map(|tag| tag.name.to_lowercase())
                    .collect()
            })
            .unwrap_or_default()
    };
    let at = now();
    let showing = Showing::parse(context.query.get("show").unwrap_or("all"));
    let view = View::read(
        &[ADMIN_STATUS_HEARTBEATS, "?show=", showing.word()].concat(),
        |key| context.query.get(key).map(str::to_string),
    );
    let wanted = view.search.to_lowercase();
    let mut rows: Vec<&(Heartbeat, Option<i64>)> = beats
        .iter()
        .filter(|(beat, _)| showing.keeps(beat))
        .filter(|(beat, _)| {
            wanted.is_empty()
                || beat.name.to_lowercase().contains(&wanted)
                || tag_words(beat).iter().any(|tag| tag.contains(&wanted))
        })
        .collect();
    match view.sort.as_ref().map(|(key, up)| (key.as_str(), *up)) {
        Some(("last", up)) => rows.sort_by_key(|(beat, _)| {
            let key = beat.last_ping_at.unwrap_or(i64::MIN);
            if up { key } else { -key }
        }),
        Some(("every", up)) => rows.sort_by_key(|(beat, _)| {
            if up {
                beat.every_seconds
            } else {
                -beat.every_seconds
            }
        }),
        Some(("name", false)) => rows.reverse(),
        _ => {}
    }
    let paged = Page::of(rows.len(), &view);
    let shown = view.shown(&OWN_COLUMNS);
    let ui = Ui::current();
    let choices: Vec<(Showing, String, usize)> = [Showing::All, Showing::Problem, Showing::Fine]
        .into_iter()
        .map(|choice| {
            let count = beats.iter().filter(|(beat, _)| choice.keeps(beat)).count();
            (choice, ui.t(choice.text()).into_owned(), count)
        })
        .collect();
    let filters = ui.t(Text::StatusBeatsFilters);
    let search = ui.t(Text::StatusBeatsSearch);
    let words = [
        ("state", ui.t(Text::StatusBeatColumnState)),
        ("every", ui.t(Text::StatusBeatColumnEvery)),
        ("grace", ui.t(Text::StatusBeatColumnGrace)),
        ("last", ui.t(Text::StatusBeatColumnLast)),
        ("took", ui.t(Text::StatusBeatColumnTook)),
    ];
    let name_word = ui.t(Text::StatusBeatColumnName);
    let mut columns = vec![Column {
        key: "name",
        label: &name_word,
        fixed: true,
    }];
    columns.extend(words.iter().map(|(key, label)| Column {
        key,
        label,
        fixed: false,
    }));
    let label = |key: &str| {
        words
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, words)| words.as_ref())
            .unwrap_or_default()
    };
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::MonitorTitle), crate::web::ui::PageHead::lead(ui.t(Text::StatusBeatsIntro))))
        (status_tabs(&ui, ADMIN_STATUS_HEARTBEATS, &[]))
        (list::bar(&view, &Bar {
            choices: Some((&filters, choices.iter().map(|(choice, words, count)| Choice {
                href: [ADMIN_STATUS_HEARTBEATS, "?show=", choice.word()].concat(),
                label: words,
                count: Some(*count),
                chosen: *choice == showing,
            }).collect())),
            search: Some(Search { label: &search, keep: vec![("show", showing.word().to_string())] }),
            columns,
            own_columns: &OWN_COLUMNS,
            actions: html! { a.button href=(HEARTBEAT_NEW) { (ui.t(Text::StatusBeatsAdd)) } },
        }))
        @if beats.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::HeartbeatsNone, Text::HeartbeatsNoneHow, Some(HEARTBEAT_NEW)))
        } @else if rows.is_empty() {
            p { (ui.t(Text::MonitorNoMatch)) }
        } @else {
            // In a wrap, as every wide table: a theme that keeps the page
            // narrow (Glitter's card) scrolls it instead of spilling it
            // (Stage 6, 2026-12-18).
            div.table-wrap {
                table.wide-table.status-beats {
                    thead { tr {
                        @if shown.contains(&"state") { th scope="col" { (label("state")) } }
                        (list::sort_head(&view, "name", &name_word))
                        @if shown.contains(&"every") { (list::sort_head(&view, "every", label("every"))) }
                        @if shown.contains(&"grace") { th scope="col" { (label("grace")) } }
                        @if shown.contains(&"last") { (list::sort_head(&view, "last", label("last"))) }
                        @if shown.contains(&"took") { th scope="col" { (label("took")) } }
                    } }
                    tbody {
                        @for (beat, took) in paged.rows(&rows) {
                            @let (state, word) = standing(beat);
                            tr {
                                @if shown.contains(&"state") { td { (chips::state(state, &ui.t(word))) (last_failed(&ui, beat)) } }
                                th scope="row" {
                                    a href=([ADMIN_STATUS_HEARTBEAT, "?id=", &beat.id.to_string()].concat()) { (beat.name) }
                                    (tag_chips(&tags, members.get(&heartbeats::address(beat.id))))
                                }
                                @if shown.contains(&"every") { td { (heartbeats::cadence(beat)) } }
                                @if shown.contains(&"grace") { td { (crate::uptime::duration_words(beat.grace_seconds)) } }
                                @if shown.contains(&"last") {
                                    td { @match beat.last_ping_at { Some(ping) => (ago(&ui, at, ping)), None => (ui.t(Text::HeartbeatNeverWord)) } }
                                }
                                @if shown.contains(&"took") {
                                    td { @match took { Some(ms) => (run_time(*ms)), None => ("\u{2013}") } }
                                }
                            }
                        }
                    }
                }
            }
            (list::pager(&view, &paged))
        }
    };
    page(&ui, Text::MonitorTitle, false, main)
}

/// `GET /admin/status/heartbeat?id=`: one heartbeat, how to ping it, and
/// its newest pings.
pub async fn one(_who: AdminSession, context: Context) -> Response {
    let Some(id) = context
        .query
        .get("id")
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return crate::web::pages::not_found::missing(&context).await;
    };
    let at = now();
    let ui = Ui::current();
    let history = Months::of(context.query.get("month"), at, &ui.time_zone);
    let (first, last) = history.span();
    let found = context
        .state
        .db
        .read(move |db| {
            let beat = heartbeats::list(db)?.into_iter().find(|beat| beat.id == id);
            let pings = heartbeats::pings(db, id)?;
            let tags = crate::uptime::groups::tags(db)?;
            let own = crate::uptime::groups::memberships(db)?.remove(&heartbeats::address(id));
            let days = heartbeats::days(db, id, &first, &last)?;
            Ok((beat, pings, tags, own, days))
        })
        .await;
    let (beat, pings, tags, own, days) = match found {
        Ok((Some(beat), pings, tags, own, days)) => (beat, pings, tags, own, days),
        Ok((None, ..)) => return crate::web::pages::not_found::missing(&context).await,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let (state, word) = standing(&beat);
    let main = html! {
        (crate::web::ui::page_head(&ui, &beat.name, crate::web::ui::PageHead::lead(ui.t(Text::StatusBeatIntro))))
        (status_tabs(&ui, ADMIN_STATUS_HEARTBEATS, &[]))
        p { a href=(ADMIN_STATUS_HEARTBEATS) { (ui.t(Text::StatusBeatsBack)) } }
        @match context.query.get("notice") {
            Some("saved") => (notice(&ui, NoticeKind::Done, Text::StatusBeatSavedNotice)),
            Some("refused") => (notice(&ui, NoticeKind::Important, Text::StatusBeatRefusedNotice)),
            Some("grace") => (notice(&ui, NoticeKind::Important, Text::HeartbeatGraceNotice)),
            Some("paused") => (notice(&ui, NoticeKind::Done, Text::StatusBeatPausedNotice)),
            Some("resumed") => (notice(&ui, NoticeKind::Done, Text::StatusBeatResumedNotice)),
            _ => {}
        }
        div {
            dl.status-figures {
                div { dt { (ui.t(Text::StatusBeatColumnState)) } dd { (chips::state(state, &ui.t(word))) (last_failed(&ui, &beat)) } }
                div { dt { (ui.t(Text::StatusBeatColumnEvery)) } dd { (heartbeats::cadence(&beat)) } }
                @if !beat.paused {
                    @let next = Moment::in_zone(heartbeats::expected(&beat), &ui.time_zone);
                    div { dt { (ui.t(Text::StatusBeatColumnNext)) } dd { time datetime=(next.machine) { (next.shown) } } }
                }
                div { dt { (ui.t(Text::StatusBeatColumnGrace)) } dd { (crate::uptime::duration_words(beat.grace_seconds)) } }
                div { dt { (ui.t(Text::StatusBeatColumnLast)) } dd { @match beat.last_ping_at { Some(ping) => (ago(&ui, at, ping)), None => (ui.t(Text::HeartbeatNeverWord)) } } }
                div { dt { (ui.t(Text::StatusBeatColumnTook)) } dd { @match took(&pings) { Some(ms) => (run_time(ms)), None => ("\u{2013}") } } }
                @if own.as_ref().is_some_and(|own| !own.tags.is_empty()) {
                    div { dt { (ui.t(Text::StatusBeatTagsLabel)) } dd { (tag_chips(&tags, own.as_ref())) } }
                }
            }
            form method="post" action=(ADMIN_UPTIME_HEARTBEAT_PAUSE) {
                (hidden_field("id", &beat.id.to_string()))
                (hidden_field("do", if beat.paused { "resume" } else { "pause" }))
                (secondary_button(&ui, if beat.paused { Text::StatusBeatResume } else { Text::StatusBeatPause }, Some((Text::ForName, &beat.name))))
            }
            @if beat.paused { p.hint { (ui.t(Text::StatusBeatPausedHint)) } }
        }
        (crate::web::ui::section(&ui, "beat-how", Text::StatusBeatHowHeading, None, html! {
            p { (ui.t(Text::StatusBeatHowRan)) }
            p { (ui.t(Text::StatusBeatHowStart)) }
            p { (ui.t(Text::StatusBeatHowFail)) }
            p { (ui.t(Text::StatusBeatHowCode)) }
            p { (ui.t(Text::StatusBeatHowRid)) }
            p { (ui.t(Text::StatusBeatHowText)) }
        }))
        (crate::web::ui::section(&ui, "beat-history", Text::StatusBeatHistoryHeading, None, month_view(&ui, beat.id, &history, &days)))
        (crate::web::ui::section(&ui, "beat-pings", Text::StatusBeatPingsHeading, None, html! {
            @if pings.is_empty() {
                p { (ui.t(Text::StatusBeatNoPings)) }
            } @else {
                div.table-wrap {
                    table.wide-table {
                        thead { tr {
                            th scope="col" { (ui.t(Text::StatusPingWhen)) }
                            th scope="col" { (ui.t(Text::StatusPingWhat)) }
                            th scope="col" { (ui.t(Text::StatusBeatColumnTook)) }
                            th scope="col" { (ui.t(Text::StatusPingHow)) }
                            th scope="col" { (ui.t(Text::StatusPingFrom)) }
                            th scope="col" { (ui.t(Text::StatusPingDetails)) }
                        } }
                        tbody {
                            @for ping in &pings {
                                @let when = Moment::in_zone(ping.at, &ui.time_zone);
                                @let (state, word) = match ping.signal {
                                    Signal::Ran => (State::Good, Text::StatusPingRan),
                                    Signal::Started => (State::Unknown, Text::StatusPingStarted),
                                    Signal::Failed => (State::Problem, Text::StatusPingFailed),
                                };
                                tr {
                                    td { time datetime=(when.machine) { (when.shown) } }
                                    td { (chips::state(state, &ui.t(word))) }
                                    td { @match ping.ms { Some(ms) => (run_time(ms)), None => ("\u{2013}") } }
                                    td { code { (ping.method) } }
                                    td { code { (ping.source) } }
                                    td {
                                        @if let Some(code) = ping.exit_code {
                                            span { (ui.t_with(Text::StatusPingExitCode, &code.to_string())) }
                                        }
                                        @if let Some(rid) = &ping.rid {
                                            (' ') span { (ui.t(Text::StatusPingRun)) (' ') code { (rid) } }
                                        }
                                        @if !ping.note.is_empty() {
                                            details.status-ping-note {
                                                summary { (note_head(&ping.note)) }
                                                pre { (ping.note) }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                p.status-scope { (ui.t_with(Text::StatusBeatKept, &heartbeats::KEPT_PINGS.to_string())) }
            }
        }))
        (crate::web::ui::section(&ui, "beat-edit", Text::StatusBeatEditHeading, None, html! {
            form method="post" action=(ADMIN_UPTIME_HEARTBEAT_EDIT) {
                (hidden_field("id", &beat.id.to_string()))
                div.field {
                    label.label for="beat-edit-name" { (ui.t(Text::HeartbeatNameLabel)) }
                    input.text-input type="text" #beat-edit-name name="name" required value=(beat.name) maxlength=(heartbeats::MOST_NAME_CHARS);
                }
                div.field {
                    label.label for="beat-edit-every" { (ui.t(Text::HeartbeatEveryLabel)) }
                    select.text-input #beat-edit-every name="every" {
                        @for seconds in with_current(&crate::web::pages::uptime_pages::EVERY_CHOICES, beat.every_seconds) {
                            option value=(seconds) selected[seconds == beat.every_seconds] { (crate::uptime::duration_words(seconds)) }
                        }
                    }
                }
                div.field {
                    label.label for="beat-edit-grace" { (ui.t(Text::HeartbeatGraceLabel)) }
                    select.text-input #beat-edit-grace name="grace" {
                        @for seconds in with_current(&crate::web::pages::uptime_pages::GRACE_CHOICES, beat.grace_seconds) {
                            option value=(seconds) selected[seconds == beat.grace_seconds] {
                                @if seconds == 0 { (ui.t(Text::HeartbeatGraceNone)) } @else { (crate::uptime::duration_words(seconds)) }
                            }
                        }
                    }
                }
                @if !tags.is_empty() {
                    fieldset.field {
                        legend.label { (ui.t(Text::StatusBeatTagsLabel)) }
                        @for tag in &tags {
                            @let box_id = ["beat-tag-", &tag.id.to_string()].concat();
                            div.choice {
                                input type="checkbox" id=(box_id) name="tag" value=(tag.id) checked[own.as_ref().is_some_and(|own| own.tags.contains(&tag.id))];
                                label for=(box_id) { span class=(crate::web::pages::monitor::tag_class(tag)) { (tag.name) } }
                            }
                        }
                    }
                }
                (schedule_fields(&ui, "beat-edit", beat.schedule.as_deref().unwrap_or(""), if beat.zone.is_empty() { heartbeats::zone_name(&ui.time_zone) } else { beat.zone.clone() }))
                (max_run_field(&ui, "beat-edit", beat.max_run_seconds))
                (submit_button(&ui, Text::StatusBeatEditSave))
            }
        }))
        form method="post" action=(ADMIN_UPTIME_HEARTBEAT_REMOVE) {
            (hidden_field("id", &beat.id.to_string()))
            (secondary_button(&ui, Text::HeartbeatRemoveButton, Some((Text::ForName, &beat.name))))
        }
    };
    page(&ui, Text::MonitorTitle, false, main)
}

/// The choices for the longest a run may take.
const RUN_CHOICES: [i64; 8] = [300, 900, 1_800, 3_600, 7_200, 21_600, 43_200, 86_400];

/// The "longest a run may take" select, on the make and edit forms.
pub(crate) fn max_run_field(ui: &Ui, id: &str, chosen: Option<i64>) -> Markup {
    let mut all = RUN_CHOICES.to_vec();
    if let Some(run) = chosen
        && !all.contains(&run)
    {
        all.push(run);
        all.sort_unstable();
    }
    html! {
        div.field {
            label.label for=(format!("{id}-max-run")) { (ui.t(Text::HeartbeatMaxRunLabel)) }
            select.text-input id=(format!("{id}-max-run")) name="max_run" aria-describedby=(format!("{id}-max-run-hint")) {
                option value="0" selected[chosen.is_none()] { (ui.t(Text::HeartbeatMaxRunOff)) }
                @for seconds in all {
                    option value=(seconds) selected[chosen == Some(seconds)] { (crate::uptime::duration_words(seconds)) }
                }
            }
            p.hint id=(format!("{id}-max-run-hint")) { (ui.t(Text::HeartbeatMaxRunHint)) }
        }
    }
}

/// The schedule and zone fields, on the make and edit forms.
pub(crate) fn schedule_fields(ui: &Ui, id: &str, schedule: &str, zone: String) -> Markup {
    html! {
        div.field {
            label.label for=(format!("{id}-schedule")) { (ui.t(Text::HeartbeatScheduleLabel)) }
            input.text-input type="text" id=(format!("{id}-schedule")) name="schedule" value=(schedule)
                maxlength=(crate::uptime::schedule::MOST_CHARS) autocomplete="off" spellcheck="false"
                aria-describedby=(format!("{id}-schedule-hint"));
            p.hint id=(format!("{id}-schedule-hint")) { (ui.t(Text::HeartbeatScheduleHint)) }
        }
        div.field {
            label.label for=(format!("{id}-zone")) { (ui.t(Text::HeartbeatZoneLabel)) }
            (crate::web::ui::grouped_select_bare("zone", &crate::auth::time_zones(), &zone))
        }
    }
}

/// The usual choices, and the one a heartbeat has now if it isn't one of them.
fn with_current(usual: &[i64], current: i64) -> Vec<i64> {
    let mut all = usual.to_vec();
    if !all.contains(&current) {
        all.push(current);
        all.sort_unstable();
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_month_asked_for_is_the_month_shown_and_nonsense_is_this_month() {
        let zone = jiff::tz::TimeZone::UTC;
        // 2026-12-21.
        let now = 1_797_811_200;
        let asked = Months::of(Some("2026-02"), now, &zone);
        let title = asked.grid.title.to_lowercase();
        assert!(
            title.starts_with("february") && title.ends_with("2026"),
            "{title}"
        );
        assert_eq!(
            (asked.before.as_str(), asked.after.as_str()),
            ("2026-01", "2026-03")
        );
        assert!(!asked.current);
        let (first, last) = asked.span();
        assert_eq!(
            (first.as_str(), last.as_str()),
            ("2026-01-26", "2026-03-01")
        );
        for nonsense in [None, Some(""), Some("junk"), Some("2026-13"), Some("20261")] {
            let months = Months::of(nonsense, now, &zone);
            let title = months.grid.title.to_lowercase();
            assert!(
                title.starts_with("december") && title.ends_with("2026"),
                "{nonsense:?}"
            );
            assert!(months.current);
        }
        // Today is marked on today's cell only.
        let today: Vec<_> = Months::of(None, now, &zone)
            .grid
            .weeks
            .into_iter()
            .flatten()
            .filter(|day| day.today)
            .map(|day| day.date)
            .collect();
        assert_eq!(today, ["2026-12-21"]);
    }

    #[test]
    fn a_run_time_is_short_in_a_cell() {
        assert_eq!(run_short(45_000), "45s");
        assert_eq!(run_short(7 * 60_000 + 29_000), "7m");
        assert_eq!(run_short(2 * 3_600_000), "2h");
        assert_eq!(run_short(2 * 3_600_000 + 5 * 60_000), "2h5m");
    }
}
