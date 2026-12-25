//! The Logs tab of a container's page (containers spec 3.5): the newest
//! lines followed live, or a search over a time window drawn once, and a
//! download of the same choice. Nothing is kept.

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::asks::{LogsAsk as RangeAsk, LogsFound};
use crate::machines::{self, Machine, words};
use crate::web::form::FormAnswers;
use crate::web::pages::common::{
    ADMIN_MACHINES_LOGS_LINES, CONTAINERS_ONE, MACHINES_CONTAINER_LOGS_TXT,
};
use crate::web::pages::container_page::container_address;
use crate::web::{Context, now};
use ghostship_proto::LogLine;
use ghostship_proto::logs::{FEATURE_LOG_REGEX, FEATURE_LOG_SEARCH, MAX_CONTAINS, MAX_LOG_SCAN};

use super::container_logs_lines::{Shown as Entry, entries, line_text, search_marker};

/// How far back a search looks (Dozzle's choices and keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    Minutes15,
    Hour,
    Hours6,
    Day,
    All,
}

impl Window {
    pub const ALL: [Window; 5] = [
        Window::Minutes15,
        Window::Hour,
        Window::Hours6,
        Window::Day,
        Window::All,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Window::Minutes15 => "15m",
            Window::Hour => "1h",
            Window::Hours6 => "6h",
            Window::Day => "24h",
            Window::All => "all",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Window::ALL.into_iter().find(|window| window.key() == key)
    }

    /// Seconds back, or `None` for everything kept.
    pub fn seconds(self) -> Option<i64> {
        match self {
            Window::Minutes15 => Some(15 * 60),
            Window::Hour => Some(3600),
            Window::Hours6 => Some(6 * 3600),
            Window::Day => Some(24 * 3600),
            Window::All => None,
        }
    }

    /// The start in nanoseconds since 1970 (0 for everything kept).
    pub fn since_ns(self, now_ns: i64) -> i64 {
        self.seconds().map_or(0, |seconds| {
            now_ns.saturating_sub(seconds.saturating_mul(1_000_000_000))
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Window::Minutes15 => words::LOGS_FROM_15M,
            Window::Hour => words::LOGS_FROM_1H,
            Window::Hours6 => words::LOGS_FROM_6H,
            Window::Day => words::LOGS_FROM_24H,
            Window::All => words::LOGS_FROM_ALL,
        }
    }

    /// "the last hour", "everything kept": inside a sentence.
    pub fn in_words(self) -> &'static str {
        match self {
            Window::Minutes15 => words::LOGS_WINDOW_15M,
            Window::Hour => words::LOGS_WINDOW_HOUR,
            Window::Hours6 => words::LOGS_WINDOW_6H,
            Window::Day => words::LOGS_WINDOW_DAY,
            Window::All => words::LOGS_WINDOW_ALL,
        }
    }
}

/// The lines to show or download.
pub const LINE_CHOICES: [u32; 3] = [200, 1000, 5000];

/// What the Logs tab was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogsAsk {
    pub search: String,
    /// `None`: no window chosen, so the newest lines are followed.
    pub window: Option<Window>,
    pub lines: u32,
    pub wrap: bool,
    pub times: bool,
    /// C6 Task 8: the search is a regular expression.
    pub regex: bool,
    /// Lines as written, instead of readable (JSON message first, ...).
    pub raw: bool,
    /// The same entry repeated is shown once with "×12".
    pub fold: bool,
    /// C6 Task 7: a range of its own, in seconds: from, and to (`None`: up to now). Chosen
    /// as `window=custom`, with `from`/`to` as seconds (links) or the form's local times.
    pub custom: Option<(i64, Option<i64>)>,
    /// Hide the lines that match the search, instead of keeping them (`hide=1`).
    pub hide: bool,
    /// Which stream is read: `STREAM_BOTH`, or only the normal (`stream=out`) or the error
    /// output (`stream=err`).
    pub stream: u8,
    /// The Logs screen's other looks (its Display menu): which stream a line came from, error
    /// lines coloured, compact lines, text size (0 small, 1 normal, 2 large), single-letter
    /// keys. Only the screen's own form says them (`display=1`); otherwise this browser's
    /// last choices stand, as with times, wrap and fold.
    pub labels: bool,
    pub highlight: bool,
    pub compact: bool,
    pub size: u8,
    pub keys: bool,
}

const NS: i64 = 1_000_000_000;

/// Seconds from a link's `1765620000` or the form's `2026-12-13T10:00` in `zone`.
fn moment(text: &str, zone: &jiff::tz::TimeZone) -> Option<i64> {
    if let Ok(seconds) = text.parse::<i64>() {
        return (seconds > 0).then_some(seconds);
    }
    let civil = jiff::civil::DateTime::strptime(crate::web::logs_bits::LOCAL_INPUT, text).ok()?;
    Some(
        civil
            .to_zoned_datetime(zone.clone())
            .ok()?
            .timestamp()
            .as_second(),
    )
}

/// `2026-12-13T10:00` in `zone`, for the form's time boxes.
pub(crate) fn local_input(seconds: i64, zone: &jiff::tz::TimeZone) -> String {
    jiff::Timestamp::from_second(seconds)
        .map(|at| {
            at.to_zoned_datetime(zone.clone())
                .strftime(crate::web::logs_bits::LOCAL_INPUT)
                .to_string()
        })
        .unwrap_or_default()
}

impl LogsAsk {
    /// Read from the address. Wrap and times are on unless the form was
    /// sent (`set=1`) without their box.
    pub fn parse(query: &FormAnswers) -> Self {
        let get = |name: &str| query.get(name).unwrap_or("");
        let search: String = get("search").trim().chars().take(MAX_CONTAINS).collect();
        let lines = get("lines")
            .parse()
            .ok()
            .filter(|lines| LINE_CHOICES.contains(lines))
            .unwrap_or(LINE_CHOICES[0]);
        let set = get("set") == "1";
        let zone = crate::web::ui::Ui::current().time_zone;
        let custom = if get("window") == "custom" {
            moment(get("from"), &zone)
                .map(|from| (from, moment(get("to"), &zone).filter(|to| *to > from)))
        } else {
            None
        };
        // What this browser last chose stands for whatever the address does not say.
        let base = crate::web::ui::Ui::current().shell.logs_view;
        let shown = |name: &str, kept: bool| if set { get(name) == "1" } else { kept };
        let screen = get("display") == "1";
        let looks = |name: &str, kept: bool| if screen { get(name) == "1" } else { kept };
        Self {
            custom,
            search,
            window: Window::from_key(get("window")),
            lines,
            wrap: shown("wrap", base.wrap),
            times: shown("times", base.times),
            regex: get("regex") == "1",
            raw: match get("style") {
                "raw" => true,
                "readable" => false,
                _ => base.raw,
            },
            fold: shown("fold", base.fold),
            hide: get("hide") == "1",
            stream: match get("stream") {
                "out" => ghostship_proto::logs::STREAM_OUT,
                "err" => ghostship_proto::logs::STREAM_ERR,
                _ => ghostship_proto::logs::STREAM_BOTH,
            },
            labels: looks("labels", base.labels),
            highlight: looks("highlight", base.highlight),
            compact: looks("compact", base.compact),
            size: match get("size") {
                "s" => 0,
                "n" => 1,
                "l" => 2,
                _ => base.size,
            },
            keys: looks("keys", base.keys),
        }
    }

    /// The looks as this browser keeps them.
    pub fn view(&self) -> crate::web::logs_view::LogsView {
        crate::web::logs_view::LogsView {
            times: self.times,
            wrap: self.wrap,
            fold: self.fold,
            labels: self.labels,
            highlight: self.highlight,
            compact: self.compact,
            raw: self.raw,
            size: self.size,
            keys: self.keys,
        }
    }

    /// `&hide=1&stream=err` and the like: the filters, as an address's query.
    pub fn filter_query(&self) -> String {
        let mut query = String::new();
        if self.hide {
            query.push_str("&hide=1");
        }
        match self.stream {
            ghostship_proto::logs::STREAM_OUT => query.push_str("&stream=out"),
            ghostship_proto::logs::STREAM_ERR => query.push_str("&stream=err"),
            _ => {}
        }
        query
    }

    /// A search or a window: answered once from a range, not followed.
    pub fn is_range(&self) -> bool {
        !self.search.is_empty()
            || self.window.is_some()
            || self.custom.is_some()
            || self.stream != ghostship_proto::logs::STREAM_BOTH
    }

    /// The range asked of the machine, in nanoseconds (an open end reaches a minute past now).
    pub fn span_ns(&self, now_ns: i64) -> (i64, i64) {
        let open_end = now_ns.saturating_add(60 * NS);
        match self.custom {
            Some((from, to)) => (
                from.saturating_mul(NS),
                to.map_or(open_end, |to| to.saturating_mul(NS)),
            ),
            None => (self.window_or_all().since_ns(now_ns), open_end),
        }
    }

    /// "the last hour", or "2026-12-13 10:00 UTC to …": inside a sentence.
    pub fn in_words(&self, zone: &jiff::tz::TimeZone) -> String {
        match self.custom {
            Some((from, to)) => words::logs_between(
                &crate::web::clock::Moment::in_zone(from, zone).shown,
                to.map(|to| crate::web::clock::Moment::in_zone(to, zone).shown)
                    .as_deref(),
            ),
            None => self.window_or_all().in_words().to_string(),
        }
    }

    /// Longer than a day: each line shows its date.
    pub fn long(&self, now_s: i64) -> bool {
        match self.custom {
            Some((from, to)) => to.unwrap_or(now_s).saturating_sub(from) > 86_400,
            None => self
                .window_or_all()
                .seconds()
                .is_none_or(|seconds| seconds > 86_400),
        }
    }

    /// The range with both ends, in seconds, that Previous and Next step from: a custom range
    /// (an open one ends now) or a chosen window ending now.
    pub fn closed_span(&self, now_s: i64) -> Option<(i64, i64)> {
        match self.custom {
            Some((from, to)) => Some((from, to.unwrap_or(now_s))),
            None => {
                let length = self.window?.seconds()?;
                Some((now_s.saturating_sub(length), now_s))
            }
        }
    }

    /// The view's choices without its range, for a link that sets one (`&window=custom…`).
    pub fn view_query(&self) -> String {
        let mut query = String::from("&set=1");
        if !self.search.is_empty() {
            query.push_str("&search=");
            query.push_str(&crate::web::form::percent_encode(&self.search));
        }
        if self.regex {
            query.push_str("&regex=1");
        }
        query.push_str(&self.filter_query());
        query.push_str("&lines=");
        query.push_str(&self.lines.to_string());
        for (on, part) in [
            (self.raw, "&style=raw"),
            (self.fold, "&fold=1"),
            (self.wrap, "&wrap=1"),
            (self.times, "&times=1"),
        ] {
            if on {
                query.push_str(part);
            }
        }
        query
    }

    /// The window a range uses: the chosen one, or everything kept for a
    /// search alone.
    pub fn window_or_all(&self) -> Window {
        self.window.unwrap_or(Window::All)
    }

    /// The choices as an address's query, after `?id=…&name=…`.
    pub fn query(&self) -> String {
        let mut query = String::new();
        if !self.search.is_empty() {
            query.push_str("&search=");
            query.push_str(&crate::web::form::percent_encode(&self.search));
        }
        if let Some(window) = self.window {
            query.push_str("&window=");
            query.push_str(window.key());
        }
        if let Some((from, to)) = self.custom {
            query.push_str(&custom_query(from, to));
        }
        if self.regex {
            query.push_str("&regex=1");
        }
        query.push_str(&self.filter_query());
        query.push_str("&lines=");
        query.push_str(&self.lines.to_string());
        query
    }
}

/// What came back for the tab.
pub enum Shown {
    /// The newest lines, followed with the script.
    Follow(Result<Vec<LogLine>, machines::Answer>),
    /// A search or window, drawn once.
    Range(Result<LogsFound, machines::Answer>),
    /// A search asked of a Ghostship without it.
    NeedsUpdate,
}

/// Asks the machine for what `ask` wants. Logged in the activity log.
pub async fn fetch(
    context: &Context,
    who: &TwoStepAdminSession,
    machine: &Machine,
    container: &str,
    ask: &LogsAsk,
) -> Shown {
    note(context, who, machine, words::logs_log(container)).await;
    let hub = machines::Hub::new(context.state.db.clone());
    ask_machine(&hub, machine, container, ask, now()).await
}

/// Notes a reading or download of logs in the activity log (`what` says whose).
pub(crate) async fn note(
    context: &Context,
    who: &TwoStepAdminSession,
    machine: &Machine,
    what: String,
) {
    let (admin, from, at) = (who.as_admin(), context.from, now());
    let name = machine.name.clone();
    let logged = context
        .state
        .db
        .call(move |db| {
            record_admin_change(
                db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((&name, &what)),
                from,
            )
        })
        .await;
    if let Err(error) = logged {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
}

/// Asks the machine for one container's lines as `ask` wants them (not logged: see [`note`]).
pub(crate) async fn ask_machine(
    hub: &machines::Hub,
    machine: &Machine,
    container: &str,
    ask: &LogsAsk,
    at: i64,
) -> Shown {
    if !ask.is_range() {
        return Shown::Follow(
            hub.logs(
                &machine.id,
                container,
                0,
                ghostship_proto::MAX_LOG_LINES.min(200),
            )
            .await,
        );
    }
    let has = |feature: &str| machine.features.iter().any(|word| word == feature);
    if !has(FEATURE_LOG_SEARCH) || (ask.regex && !has(FEATURE_LOG_REGEX)) {
        return Shown::NeedsUpdate;
    }
    Shown::Range(
        hub.logs_range(&machine.id, range_ask(container, ask, at, CHART_BARS))
            .await,
    )
}

/// `&window=custom&from=…&to=…`
pub fn custom_query(from: i64, to: Option<i64>) -> String {
    match to {
        Some(to) => format!("&window=custom&from={from}&to={to}"),
        None => format!("&window=custom&from={from}"),
    }
}

/// The bars of the volume chart asked for (Dozzle's default; dropped for an older Ghostship).
const CHART_BARS: u32 = 60;

fn range_ask(container: &str, ask: &LogsAsk, at: i64, bars: u32) -> RangeAsk {
    let (since_ns, until_ns) = ask.span_ns(at.saturating_mul(NS));
    RangeAsk {
        bars,
        container: container.to_string(),
        since_ns,
        until_ns,
        contains: ask.search.clone(),
        most: ask.lines,
        regex: ask.regex,
        invert: ask.hide && !ask.search.is_empty(),
        stream: ask.stream,
    }
}

/// `HH:MM:SS`, with the date when `dated`, in the person's own time zone (as the range boxes).
pub(crate) fn time_of(at_ns: i64, dated: bool) -> String {
    time_in(at_ns, dated, &crate::web::ui::Ui::current().time_zone)
}

/// The same in a given zone.
pub(crate) fn time_in(at_ns: i64, dated: bool, zone: &jiff::tz::TimeZone) -> String {
    if at_ns <= 0 {
        return String::new();
    }
    let shown = if dated {
        crate::web::logs_bits::LINE_TIME
    } else {
        crate::web::logs_bits::CLOCK_TIME
    };
    jiff::Timestamp::from_nanosecond(i128::from(at_ns))
        .map(|at| {
            at.to_zoned_datetime(zone.clone())
                .strftime(shown)
                .to_string()
        })
        .unwrap_or_default()
}

/// One entry as a list item; `badge` names its container (index for the colour) on a page of
/// several containers' logs.
pub(crate) fn entry_item(
    entry: &Entry,
    badge: Option<(usize, &str)>,
    ask: &LogsAsk,
    marker: Option<&regex::Regex>,
    dated: bool,
    explanations: &[crate::log_help::Explanation],
) -> Markup {
    let first = entry.lines.first().map(String::as_str).unwrap_or_default();
    html! {
        li class=(entry.class()) data-at=(entry.at_ns) {
            @if let Some((index, name)) = badge {
                span class=(crate::web::logs_bits::source_class(index)) { (name) } (words::SPACE)
            }
            span.log-time { (time_of(entry.at_ns, dated)) }
            @if entry.error_stream { (' ') span.log-stream { (words::LOGS_ERR) } }
            (' ')
            span.log-text { (line_text(first, !ask.raw, marker)) }
            @if entry.repeats > 1 {
                (' ') span.log-repeats title=(words::logs_repeated(entry.repeats)) { "×" (entry.repeats) }
            }
            @for more in entry.lines.iter().skip(1) {
                span.log-more { (line_text(more, !ask.raw, marker)) }
            }
            @if let Some(help) = crate::log_help::explain(explanations, first) {
                details.log-help {
                    summary { (words::LOG_HELP_SUMMARY) (' ') (help.title) }
                    p { (help.means) }
                    p { strong { (words::LOG_HELP_TRY) } (' ') (help.to_try) }
                }
            }
        }
    }
}

pub(crate) fn list_class(ask: &LogsAsk) -> String {
    let mut class = String::from("log-lines");
    if ask.wrap {
        class.push_str(crate::web::logs_bits::WRAP);
    }
    if !ask.times {
        class.push_str(crate::web::logs_bits::NO_TIMES);
    }
    class
}

fn form(machine: &Machine, container: &str, ask: &LogsAsk) -> Markup {
    let hidden = html! {
        input type="hidden" name="id" value=(machine.id);
        input type="hidden" name="name" value=(container);
        input type="hidden" name="tab" value="logs";
        input type="hidden" name="full" value="1";
    };
    let clear = [
        container_address(&machine.id, container, Some("logs")).as_str(),
        FULL,
    ]
    .concat();
    let download = [
        MACHINES_CONTAINER_LOGS_TXT,
        "?id=",
        machine.id.as_str(),
        "&name=",
        container,
        &ask.query(),
    ]
    .concat();
    toolbar(CONTAINERS_ONE, hidden, ask, &clear, &download)
}

/// Added to the page's address for the full-width views.
const FULL: &str = "&full=1";

/// The compact bar over the two-column page's log: search, time window, times, wrap, a
/// Follow toggle, a small popover for your own range, download, and the way to the full tools.
/// What it doesn't show (regular expression, fold, lines, style) rides along. Follow is the
/// newest lines as they come: any search or window is a look at one stretch instead.
pub fn compact_bar(machine: &Machine, container: &str, ask: &LogsAsk) -> Markup {
    let following = !ask.is_range();
    let here = container_address(&machine.id, container, Some("logs"));
    let download = [
        MACHINES_CONTAINER_LOGS_TXT,
        "?id=",
        machine.id.as_str(),
        "&name=",
        container,
        &ask.query(),
    ]
    .concat();
    let full = [here.as_str(), FULL, &ask.query()].concat();
    // Following goes back to the newest lines; pausing keeps the last hour in view.
    let toggle = if following {
        let paused = LogsAsk {
            window: Some(Window::Hour),
            ..ask.clone()
        };
        [here.as_str(), "&set=1", &paused.query()].concat()
    } else {
        here.clone()
    };
    let zone = crate::web::ui::Ui::current().time_zone;
    // Both forms carry what the other has chosen, so neither undoes it. The bar's own form
    // has Times and Wrap as ticks; the range form carries them as they are now.
    let carried = |range_form: bool| {
        html! {
            input type="hidden" name="id" value=(machine.id);
            input type="hidden" name="name" value=(container);
            input type="hidden" name="tab" value="logs";
            input type="hidden" name="set" value="1";
            input type="hidden" name="lines" value=(ask.lines);
            @if range_form && !ask.search.is_empty() { input type="hidden" name="search" value=(ask.search); }
            @if range_form && ask.times { input type="hidden" name="times" value="1"; }
            @if range_form && ask.wrap { input type="hidden" name="wrap" value="1"; }
            // The bar's own form keeps a chosen range of its own when Times or Wrap is changed.
            @if !range_form {
                @if let Some((from, to)) = ask.custom {
                    input type="hidden" name="from" value=(from);
                    @if let Some(to) = to { input type="hidden" name="to" value=(to); }
                }
            }
            @if ask.regex { input type="hidden" name="regex" value="1"; }
            @if ask.fold { input type="hidden" name="fold" value="1"; }
            @if ask.raw { input type="hidden" name="style" value="raw"; }
        }
    };
    html! {
        div.ct-logbar {
            form.ct-logform method="get" action=(CONTAINERS_ONE) {
                (carried(false))
                div.ct-search {
                    label.visually-hidden for="ct-search" { (words::LOGS_SEARCH) }
                    input.text-input #ct-search type="search" name="search" value=(ask.search) maxlength=(MAX_CONTAINS)
                        placeholder=(words::CT_SEARCH_HINT) autocomplete="off" spellcheck="false";
                }
                div.ct-window {
                    label.visually-hidden for="ct-window" { (words::LOGS_FROM) }
                    select #ct-window name="window" {
                        option value="" selected[ask.window.is_none() && ask.custom.is_none()] { (words::LOGS_FROM_LIVE) }
                        @for window in Window::ALL {
                            option value=(window.key()) selected[ask.window == Some(window)] { (window.label()) }
                        }
                        // Your own range is set in the popover; here it shows when it is the one chosen.
                        @if ask.custom.is_some() {
                            option value="custom" selected { (words::LOGS_FROM_CUSTOM) }
                        }
                    }
                }
                label.ct-toggle { input type="checkbox" name="times" value="1" checked[ask.times]; (words::SPACE) (words::CT_TIMES) }
                label.ct-toggle { input type="checkbox" name="wrap" value="1" checked[ask.wrap]; (words::SPACE) (words::CT_WRAP) }
                button.button.button-secondary type="submit" data-apply { (words::LOGS_APPLY) }
            }
            details.ct-range {
                summary.button.button-secondary.ct-icon-button title=(words::LOGS_FROM_CUSTOM) aria-label=(words::LOGS_FROM_CUSTOM) {
                    (crate::web::shell::icon("calendar"))
                }
                form.ct-pop method="get" action=(CONTAINERS_ONE) {
                    (carried(true))
                    input type="hidden" name="window" value="custom";
                    div.logs-field {
                        label for="ct-range-from" { (words::LOGS_RANGE_FROM) }
                        input.text-input #ct-range-from type="datetime-local" name="from"
                            value=(ask.custom.map(|(from, _)| local_input(from, &zone)).unwrap_or_default());
                    }
                    div.logs-field {
                        label for="ct-range-to" { (words::LOGS_RANGE_TO) }
                        input.text-input #ct-range-to type="datetime-local" name="to"
                            value=(ask.custom.and_then(|(_, to)| to).map(|to| local_input(to, &zone)).unwrap_or_default());
                    }
                    button.button type="submit" { (words::LOGS_APPLY) }
                }
            }
            a.button.button-secondary.ct-follow href=(toggle) aria-pressed=(following) {
                @if following { span.ct-live-dot aria-hidden="true" {} }
                (if following { words::CT_FOLLOWING } else { words::CT_FOLLOW })
            }
            a.button.button-secondary.ct-icon-button href=(download) download title=(words::LOGS_DOWNLOAD) aria-label=(words::LOGS_DOWNLOAD) {
                (crate::web::shell::icon("download"))
            }
            a.button.button-secondary.ct-icon-button href=(full) title=(words::CT_FULL_TITLE) aria-label=(words::CT_FULL) {
                (crate::web::shell::icon("external-link"))
            }
        }
    }
}

/// The Logs choices (search, window, lines, style, boxes, buttons), for one container's tab
/// or several containers' page (C6 Task 6): `hidden` says which, `clear` and `download` are
/// the buttons' addresses.
pub(crate) fn toolbar(
    action: &str,
    hidden: Markup,
    ask: &LogsAsk,
    clear: &str,
    download: &str,
) -> Markup {
    let zone = crate::web::ui::Ui::current().time_zone;
    html! {
        form.logs-toolbar method="get" action=(action) {
            (hidden)
            input type="hidden" name="set" value="1";
            div.logs-field.logs-search {
                label for="logs-search" { (words::LOGS_SEARCH) }
                input.text-input #logs-search type="search" name="search" value=(ask.search) maxlength=(MAX_CONTAINS) autocomplete="off" spellcheck="false";
            }
            div.logs-field {
                label for="logs-window" { (words::LOGS_FROM) }
                select #logs-window name="window" {
                    option value="" selected[ask.window.is_none() && ask.custom.is_none()] { (words::LOGS_FROM_LIVE) }
                    @for window in Window::ALL {
                        option value=(window.key()) selected[ask.window == Some(window)] { (window.label()) }
                    }
                    option value="custom" selected[ask.custom.is_some()] { (words::LOGS_FROM_CUSTOM) }
                }
            }
            // C6 Task 7: used when "Custom range" is chosen; To left empty keeps up to now.
            div.logs-field {
                label for="logs-range-from" { (words::LOGS_RANGE_FROM) }
                input.text-input #logs-range-from type="datetime-local" name="from"
                    value=(ask.custom.map(|(from, _)| local_input(from, &zone)).unwrap_or_default());
            }
            div.logs-field {
                label for="logs-range-to" { (words::LOGS_RANGE_TO) }
                input.text-input #logs-range-to type="datetime-local" name="to"
                    value=(ask.custom.and_then(|(_, to)| to).map(|to| local_input(to, &zone)).unwrap_or_default());
            }
            div.logs-field {
                label for="logs-lines" { (words::LOGS_LINES) }
                select #logs-lines name="lines" {
                    @for lines in LINE_CHOICES {
                        option value=(lines) selected[ask.lines == lines] { (lines) }
                    }
                }
            }
            div.logs-field {
                label for="logs-style" { (words::LOGS_STYLE) }
                select #logs-style name="style" {
                    option value="readable" selected[!ask.raw] { (words::LOGS_STYLE_READABLE) }
                    option value="raw" selected[ask.raw] { (words::LOGS_STYLE_RAW) }
                }
            }
            div.logs-checks {
                label { input type="checkbox" name="regex" value="1" checked[ask.regex]; (words::SPACE) (words::LOGS_REGEX) }
                label { input type="checkbox" name="fold" value="1" checked[ask.fold]; (words::SPACE) (words::LOGS_FOLD) }
                label { input type="checkbox" name="wrap" value="1" checked[ask.wrap]; (words::SPACE) (words::LOGS_WRAP) }
                label { input type="checkbox" name="times" value="1" checked[ask.times]; (words::SPACE) (words::LOGS_TIMES) }
            }
            div.logs-buttons {
                button.button type="submit" { (words::LOGS_APPLY) }
                @if ask.is_range() {
                    a.button.button-secondary href=(clear) { (words::LOGS_CLEAR) }
                }
                a.button.button-secondary href=(download) download { (words::LOGS_DOWNLOAD) }
                // Copying needs the script (machine-logs.js shows these).
                button.button.button-secondary type="button" data-copy="lines" hidden { (words::LOGS_COPY_LINES) }
                button.button.button-secondary type="button" data-copy="link" hidden { (words::LOGS_COPY_LINK) }
                span.logs-copied role="status" data-copied=(words::LOGS_COPIED) {}
            }
        }
    }
}

/// The tab's body.
pub fn logs_view(
    machine: &Machine,
    container: &str,
    ask: &LogsAsk,
    shown: &Shown,
    explanations: &[crate::log_help::Explanation],
    zone: &jiff::tz::TimeZone,
) -> Markup {
    let base = [
        container_address(&machine.id, container, Some("logs")).as_str(),
        FULL,
    ]
    .concat();
    html! {
        (form(machine, container, ask))
        p.hint { (words::LOGS_TAB_INTRO) }
        (logs_body(machine, container, ask, shown, explanations, zone, &base))
    }
}

/// The lines (or why there are none) without the choices above them; `base` is the page's
/// address up to the choices, for the steps and the volume chart.
pub fn logs_body(
    machine: &Machine,
    container: &str,
    ask: &LogsAsk,
    shown: &Shown,
    explanations: &[crate::log_help::Explanation],
    zone: &jiff::tz::TimeZone,
    base: &str,
) -> Markup {
    let source = [
        ADMIN_MACHINES_LOGS_LINES,
        "?id=",
        machine.id.as_str(),
        "&container=",
        container,
    ]
    .concat();
    let today = now() - now().rem_euclid(86_400);
    let marker = search_marker(&ask.search, ask.regex);
    let style = if ask.raw { "raw" } else { "readable" };
    html! {
        @match shown {
            Shown::NeedsUpdate => p.notice { (words::LOGS_SEARCH_UPDATE) },
            Shown::Follow(Err(answer)) | Shown::Range(Err(answer)) => {
                p.notice.notice-important role="status" { (words::answer(answer).1) }
            }
            Shown::Follow(Ok(lines)) => {
                @if lines.is_empty() { p { (words::LOGS_NONE) } }
                p.notice.notice-important #log-stopped hidden role="status" { (words::LOGS_STOPPED) }
                ol #log-lines class=(list_class(ask)) data-source=([source.as_str(), "&style=", style, "&fold=", if ask.fold { "1" } else { "0" }].concat())
                    data-since=(lines.iter().map(|l| l.at_ns).max().unwrap_or(0).to_string())
                    data-help-summary=(words::LOG_HELP_SUMMARY) data-help-try=(words::LOG_HELP_TRY)
                    data-copy-line=(words::LR_COPY_LINE) {
                    @for entry in entries(lines, ask.fold) {
                        (entry_item(&entry, None, ask, None, entry.at_ns / 1_000_000_000 < today, explanations))
                    }
                }
                script src=(crate::web::assets::MACHINE_LOGS_SCRIPT_PATH) defer {}
            }
            Shown::Range(Ok(found)) => {
                @let long = ask.long(now());
                p.notice role="status" {
                    @if ask.search.is_empty() { (words::LOGS_NO_FOLLOW_RANGE) } @else { (words::LOGS_NO_FOLLOW) }
                }
                (steps(base, ask, now()))
                @if let Some(counts) = &found.counts { (chart(base, ask, counts, zone)) }
                @if found.lines.is_empty() {
                    p { (words::logs_no_match(&ask.search, &ask.in_words(zone))) }
                } @else if found.cut {
                    p { (words::logs_found_cut(found.lines.len())) }
                } @else {
                    p { (words::logs_found(found.lines.len())) }
                }
                @if found.cut {
                    @if let Some(oldest) = found.oldest_ns {
                        @let at = crate::web::clock::Moment::in_zone(oldest / 1_000_000_000, zone);
                        p.hint { (words::logs_searched_back(&at.shown)) }
                    }
                    @if found.scanned >= MAX_LOG_SCAN { p.hint { (words::LOGS_SCAN_CUT) } }
                }
                @if !found.lines.is_empty() {
                    ol #log-lines class=(list_class(ask)) {
                        @for entry in entries(&found.lines, ask.fold) {
                            (entry_item(&entry, None, ask, marker.as_ref(), long || entry.at_ns / 1_000_000_000 < today, explanations))
                        }
                    }
                    script src=(crate::web::assets::MACHINE_LOGS_SCRIPT_PATH) defer {}
                }
            }
        }
    }
}

/// Previous window / Next window (Dozzle's), the same length before and after; Next only
/// while it ends before now. `base` is the page's address up to its choices.
pub(crate) fn steps(base: &str, ask: &LogsAsk, now_s: i64) -> Markup {
    let Some((from, to)) = ask.closed_span(now_s) else {
        return html! {};
    };
    let length = to.saturating_sub(from).max(1);
    let view = ask.view_query();
    let previous = [
        base,
        view.as_str(),
        custom_query(from.saturating_sub(length), Some(from)).as_str(),
    ]
    .concat();
    let next = (to < now_s).then(|| {
        let end = to.saturating_add(length);
        let end = (end < now_s).then_some(end);
        [base, view.as_str(), custom_query(to, end).as_str()].concat()
    });
    html! {
        p.logs-steps {
            a.button.button-secondary href=(previous) { (words::LOGS_PREVIOUS) }
            @if let Some(next) = next {
                a.button.button-secondary href=(next) { (words::LOGS_NEXT) }
            }
        }
    }
}

/// Dozzle's log volume chart: one bar per round stretch of time (lines, with errors in red),
/// each a link to that stretch. SVG attributes only (the page allows no inline styles).
pub(crate) fn chart(
    base: &str,
    ask: &LogsAsk,
    counts: &ghostship_proto::logs::LogCounts,
    zone: &jiff::tz::TimeZone,
) -> Markup {
    const HEIGHT: u32 = 40;
    let most = counts
        .bars
        .iter()
        .map(|bar| bar[0])
        .max()
        .unwrap_or(0)
        .max(1);
    let scaled = |value: u32| -> u32 {
        let height = u64::from(value) * u64::from(HEIGHT) / u64::from(most);
        let height = u32::try_from(height).unwrap_or(HEIGHT);
        if value > 0 { height.max(1) } else { 0 }
    };
    let width = counts.bars.len().saturating_mul(10);
    let view = ask.view_query();
    let start_s = counts.start_ns.div_euclid(NS);
    let total: u64 = counts.bars.iter().map(|bar| u64::from(bar[0])).sum();
    let errors: u64 = counts.bars.iter().map(|bar| u64::from(bar[1])).sum();
    let bars: Vec<(usize, i64, [u32; 2])> = counts
        .bars
        .iter()
        .enumerate()
        .map(|(index, bar)| {
            let step = i64::try_from(index)
                .unwrap_or(0)
                .saturating_mul(counts.width_s);
            (index.saturating_mul(10), start_s.saturating_add(step), *bar)
        })
        .collect();
    html! {
        figure.log-chart {
            svg viewBox=(crate::web::logs_bits::chart_box(width, HEIGHT)) preserveAspectRatio="none" role="img"
                aria-label=(words::logs_chart_label(total, errors)) {
                @for (x, from, bar) in bars {
                    a href=([base, view.as_str(), custom_query(from, Some(from.saturating_add(counts.width_s))).as_str()].concat()) {
                        title { (words::logs_bar(&crate::web::clock::Moment::in_zone(from, zone).shown, bar[0], bar[1])) }
                        rect.log-bar-space x=(x) y="0" width="10" height=(HEIGHT) {}
                        rect.log-bar x=(x + 1) y=(HEIGHT - scaled(bar[0])) width="8" height=(scaled(bar[0])) {}
                        rect.log-bar-errors x=(x + 1) y=(HEIGHT - scaled(bar[1])) width="8" height=(scaled(bar[1])) {}
                    }
                }
            }
            figcaption.hint { (words::logs_chart_label(total, errors)) }
        }
    }
}

/// `machine-container-20261213T120000Z.log`, with anything but
/// `[A-Za-z0-9._-]` made `-`.
pub fn file_name(machine: &str, container: &str, at: i64) -> String {
    let safe = |text: &str| -> String {
        text.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    };
    let stamp = jiff::Timestamp::from_second(at)
        .map(|moment| {
            moment
                .strftime(crate::web::logs_bits::FILE_TIME)
                .to_string()
        })
        .unwrap_or_default();
    [
        safe(machine),
        "-".into(),
        safe(container),
        "-".into(),
        stamp,
        ".log".into(),
    ]
    .concat()
}

/// One container's lines for a file, with the file's first line saying what it holds: every
/// line kept within the choice with log search, else the newest lines the old way.
pub(crate) async fn file_lines(
    hub: &machines::Hub,
    machine: &Machine,
    name: &str,
    ask: &LogsAsk,
    at: i64,
) -> Result<(String, Vec<LogLine>), machines::Answer> {
    if machine
        .features
        .iter()
        .any(|word| word == FEATURE_LOG_SEARCH)
    {
        let head = if ask.is_range() {
            words::logs_file_head(
                &ask.search,
                &ask.in_words(&crate::web::ui::Ui::current().time_zone),
                ask.lines,
            )
        } else {
            words::logs_file_head_all(ask.lines)
        };
        let found = hub
            .logs_range(&machine.id, range_ask(name, ask, at, 0))
            .await?;
        Ok((head, found.lines))
    } else {
        let lines = hub
            .logs(&machine.id, name, 0, ghostship_proto::MAX_LOG_LINES)
            .await?;
        Ok((
            words::logs_file_head_all(ghostship_proto::MAX_LOG_LINES),
            lines,
        ))
    }
}

/// `GET /machines/container/logs.txt`: the same choice as the tab, as a
/// text file. Same-site only, two-step, logged, never kept.
/// The text file: its head, then each line with its date and time, the
/// error mark, and secrets hidden (again).
pub(crate) fn file_body(head: &str, lines: &[ghostship_proto::LogLine]) -> String {
    let mut body = words::redact(head);
    body.push('\n');
    for line in lines.iter().take(MAX_LOG_SCAN as usize) {
        body.push_str(&time_in(line.at_ns, true, &jiff::tz::TimeZone::UTC));
        body.push(' ');
        if line.error_stream {
            body.push_str(words::LOGS_ERR);
            body.push(' ');
        }
        body.push_str(&words::hide_log(&line.text));
        body.push('\n');
    }
    body
}

pub async fn download(who: TwoStepAdminSession, context: Context) -> Response {
    if context
        .fetch_site
        .as_deref()
        .is_some_and(|site| site != "same-origin" && site != "none")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let id = context.query.get("id").unwrap_or("").to_string();
    let name = context.query.get("name").unwrap_or("").to_string();
    if !words::container_name_ok(&name) {
        return StatusCode::NOT_FOUND.into_response();
    }
    if crate::web::pages::admin_machines::owners_machine_for_co_admin(
        &context,
        who.account_id(),
        &id,
    )
    .await
    .unwrap_or(true)
    {
        return (StatusCode::FORBIDDEN, words::LOGS_OWNER_ONLY).into_response();
    }
    let lookup = id.clone();
    let Some(machine) = context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
        .ok()
        .flatten()
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !machine.allowed.iter().any(|word| word == "logs") {
        return (StatusCode::FORBIDDEN, words::LOGS_OFF).into_response();
    }
    let ask = LogsAsk::parse(&context.query);
    let at = now();
    let hub = machines::Hub::new(context.state.db.clone());
    let (head, lines) = match file_lines(&hub, &machine, &name, &ask, at).await {
        Ok(found) => found,
        Err(answer) => {
            return (StatusCode::BAD_GATEWAY, words::answer(&answer).1).into_response();
        }
    };
    let (admin, from, machine_name, what) = (
        who.as_admin(),
        context.from,
        machine.name.clone(),
        words::logs_download_log(&name),
    );
    let logged = context
        .state
        .db
        .call(move |db| {
            record_admin_change(
                db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((&machine_name, &what)),
                from,
            )
        })
        .await;
    if let Err(error) = logged {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
    let body = file_body(&head, &lines);
    let disposition = crate::web::logs_bits::attachment(&file_name(&machine.name, &name, at));
    (
        [
            (
                header::CONTENT_TYPE,
                crate::web::logs_bits::TEXT_PLAIN.to_string(),
            ),
            (header::CONTENT_DISPOSITION, disposition),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
#[path = "../container_logs_tests.rs"]
mod tests;
