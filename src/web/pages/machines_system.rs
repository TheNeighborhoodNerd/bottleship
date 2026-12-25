//! A host's System tab (0.0.6): the host itself, read from its Ghostship
//! when the page is opened and kept nowhere: its system logs (systemd's
//! journal), disks, network settings and accounts.
//!
//! Each part is off until the host's own `GHOSTSHIP_ALLOW` names its word.
//! They can show private things, so they need the second step, and on a host
//! the Admin added they are the Admin's alone, like container logs (#211).

use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use ghostship_proto::system::{
    self, Bars, BarsAsk, JournalAsk, JournalFilter, JournalLine, JournalPage, Least, MAX_LINES,
};
use ghostship_proto::{host_changes, host_sheets};
use jiff::tz::TimeZone;
use maud::{Markup, html};

use crate::auth::TwoStepAdminSession;
use crate::machines::{self, Machine, system_words as words};
use crate::web::form::{FormAnswers, percent_encode};
use crate::web::pages::common::MACHINES_SYSTEM_LOGS;
use crate::web::pages::machines_system_changes::{self as changing, Changing};
use crate::web::pages::machines_system_sheets as sheets;
use crate::web::pages::machines_tabs::{One, Tab, tab_address};
use crate::web::pieces::chips::{self, Needs};
use crate::web::pieces::tabs::{Choice, choice};
use crate::web::shell::icon;
use crate::web::system_bits as bits;
use crate::web::ui::Ui;
use crate::web::{Context, now};

/// The bars in the chart.
const BARS: u32 = 96;
/// How many answers a download is put together from, at most.
const FILE_PAGES: usize = 25;

/// What the log page's address asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub search: String,
    pub least: Least,
    /// As typed, for the box.
    pub service: String,
    /// Its place in [`words::RANGES`].
    pub range: usize,
    /// Older than this place in the journal.
    pub before: String,
}

impl Shown {
    pub fn from_query(query: &FormAnswers) -> Self {
        let text = |name: &str, most: usize| -> String {
            query
                .get(name)
                .unwrap_or("")
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(most)
                .collect()
        };
        Self {
            search: text("q", system::MAX_SEARCH),
            least: match query.get("least") {
                Some("warnings") => Least::Warnings,
                Some("errors") => Least::Errors,
                _ => Least::Everything,
            },
            service: text("service", system::MAX_UNIT),
            range: words::RANGES
                .iter()
                .position(|(key, ..)| query.get("time") == Some(key))
                .unwrap_or(1),
            before: query
                .get("before")
                .filter(|cursor| system::cursor_ok(cursor))
                .unwrap_or("")
                .to_string(),
        }
    }

    fn range(&self) -> (&'static str, i64, &'static str) {
        words::RANGES
            .get(self.range)
            .copied()
            .unwrap_or(words::RANGES[1])
    }

    /// The service as systemd names it: "ssh" is "ssh.service".
    pub fn unit(&self) -> Option<String> {
        let typed = self.service.as_str();
        if typed.is_empty() || typed.eq_ignore_ascii_case(system::KERNEL) {
            return Some(typed.to_ascii_lowercase());
        }
        let named = if typed.contains('.') {
            typed.to_string()
        } else {
            [typed, ".service"].concat()
        };
        system::unit_ok(&named).then_some(named)
    }

    fn filter(&self, at: i64) -> Option<JournalFilter> {
        Some(JournalFilter {
            since: at - self.range().1,
            until: 0,
            least: self.least,
            unit: self.unit()?,
            contains: self.search.clone(),
        })
    }

    fn least_key(&self) -> &'static str {
        match self.least {
            Least::Everything => "",
            Least::Warnings => "warnings",
            Least::Errors => "errors",
        }
    }

    /// The same choice as an address's tail.
    fn query(&self) -> String {
        let mut tail = ["&time=", self.range().0].concat();
        for (name, value) in [
            ("&q=", self.search.as_str()),
            ("&least=", self.least_key()),
            ("&service=", self.service.as_str()),
        ] {
            if !value.is_empty() {
                tail.push_str(name);
                tail.push_str(&percent_encode(value));
            }
        }
        tail
    }
}

fn allowed(machine: &Machine, word: &str) -> bool {
    machine.allowed.iter().any(|given| given == word)
}

fn features(machine: &Machine, feature: &str) -> bool {
    machine.features.iter().any(|given| given == feature)
}

/// Why a part can't be shown, or nothing.
fn missing(machine: &Machine, word: &str, feature: &str) -> Option<Markup> {
    if !features(machine, feature) {
        return Some(chips::needs_ghostship(Needs::Update));
    }
    if !allowed(machine, word) {
        return Some(html! {
            div.empty-note.needs-ghostship { p { (words::how_to_allow(word)) } }
        });
    }
    None
}

/// The tab's parts, each with its own word on the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Logs,
    Disks,
    Network,
    Accounts,
}

impl Part {
    pub const ALL: [Self; 4] = [Self::Logs, Self::Disks, Self::Network, Self::Accounts];

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|part| part.key() == key)
            .unwrap_or(Self::Logs)
    }

    fn key(self) -> &'static str {
        match self {
            Self::Logs => "logs",
            Self::Disks => "disks",
            Self::Network => "network",
            Self::Accounts => "accounts",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Logs => words::LOGS,
            Self::Disks => words::DISKS,
            Self::Network => words::NETWORK,
            Self::Accounts => words::ACCOUNTS,
        }
    }

    /// The host's word for it, and what its Ghostship must know.
    fn needs(self) -> (&'static str, &'static str) {
        match self {
            Self::Logs => (system::WORD_LOGS, system::FEATURE_SYSTEM_LOGS),
            Self::Disks => (host_sheets::WORD_DISKS, host_sheets::FEATURE_DISKS),
            Self::Network => (host_sheets::WORD_NETWORK, host_sheets::FEATURE_NETWORK),
            Self::Accounts => (host_sheets::WORD_ACCOUNTS, host_sheets::FEATURE_ACCOUNTS),
        }
    }

    /// The host's word for changing it.
    fn change_word(self) -> Option<&'static str> {
        match self {
            Self::Logs => None,
            Self::Disks => Some(host_changes::WORD_DISKS),
            Self::Network => Some(host_changes::WORD_NETWORK),
            Self::Accounts => Some(host_changes::WORD_ACCOUNTS),
        }
    }

    pub fn address(self, machine: &str) -> String {
        [&tab_address(machine, Tab::System), "&part=", self.key()].concat()
    }
}

/// The tab's body, under the host's header and tabs.
pub async fn body(context: &Context, account: crate::auth::AccountId, one: &One<'_>) -> Markup {
    let machine = one.machine;
    let part = Part::from_key(context.query.get("part").unwrap_or(""));
    let choices: Vec<Choice<'_>> = Part::ALL
        .into_iter()
        .map(|choice| Choice {
            href: choice.address(&machine.id),
            label: choice.label(),
            count: None,
            chosen: choice == part,
        })
        .collect();
    let (word, feature) = part.needs();
    let inside = if !one.two_step {
        html! { p.notice.notice-important { (words::NEEDS_TWO_STEP) } }
    } else if let Some(missing) = missing(machine, word, feature) {
        missing
    } else if crate::web::pages::admin_machines::owners_machine_for_co_admin(
        context,
        account,
        &machine.id,
    )
    .await
    .unwrap_or(true)
    {
        html! { p.notice { (words::OWNER_ONLY) } }
    } else {
        read(context, one, part).await
    };
    let said = context.query.get("said").and_then(machines::take_answer);
    html! {
        div.machine-tab.sys {
            (choice(words::PARTS, &choices))
            @if let Some((ok, said)) = said { p.notice.notice-important[!ok] role="status" { (said) } }
            (inside)
        }
    }
}

/// One part, asked of the host now.
async fn read(context: &Context, one: &One<'_>, part: Part) -> Markup {
    let hub = machines::Hub::new(context.state.db.clone());
    let machine = one.machine;
    let failed = |answer: machines::Answer| {
        html! { p.notice.notice-important role="status" { (words::not_read(&answer)) } }
    };
    let changes = Changing {
        machine,
        part,
        allowed: part.change_word().is_some_and(|word| {
            allowed(machine, word) && features(machine, host_changes::FEATURE_CHANGES)
        }),
        what: context.query.get(bits::DO).unwrap_or(""),
        on: context.query.get(bits::ON).unwrap_or(""),
    };
    match part {
        Part::Logs => {
            let shown = Shown::from_query(&context.query);
            let at = now();
            let asked = match shown.filter(at) {
                None => Err(words::BAD_SERVICE.to_string()),
                Some(filter) => hub
                    .journal(
                        &machine.id,
                        JournalAsk {
                            filter,
                            cursor: shown.before.clone(),
                            newer: false,
                            most: MAX_LINES,
                        },
                    )
                    .await
                    .map_err(|answer| machines::words::answer(&answer).1.to_string()),
            };
            logs(machine, &shown, &asked, at, one.zone)
        }
        Part::Disks => match hub.host_disks(&machine.id).await {
            Ok(sheet) => sheets::disks(one, &sheet, &changes),
            Err(answer) => failed(answer),
        },
        Part::Network => {
            let waiting = changing::waiting(machine, context.query.get(bits::TRIAL));
            match hub.host_network(&machine.id, waiting.is_some()).await {
                Ok(sheet) => sheets::network(&sheet, &changes),
                Err(answer) => waiting.unwrap_or_else(|| failed(answer)),
            }
        }
        Part::Accounts => match hub.host_accounts(&machine.id).await {
            Ok(sheet) => sheets::accounts(&sheet, one.now, &changes),
            Err(answer) => failed(answer),
        },
    }
}

/// The search row, the chart, the lines.
pub fn logs(
    machine: &Machine,
    shown: &Shown,
    asked: &Result<JournalPage, String>,
    at: i64,
    zone: &TimeZone,
) -> Markup {
    let base = [tab_address(&machine.id, Tab::System), shown.query()].concat();
    let source = [
        MACHINES_SYSTEM_LOGS,
        "?id=",
        &percent_encode(&machine.id),
        &shown.query(),
    ]
    .concat();
    html! {
        form.logs-toolbar.sys-search method="get" action=(crate::web::pages::common::MACHINES_ONE) {
            input type="hidden" name="id" value=(machine.id);
            input type="hidden" name="tab" value=(Tab::System.key());
            div.logs-field.logs-search {
                label for="sys-q" { (words::SEARCH) }
                input.text-input #sys-q type="search" name="q" value=(shown.search) maxlength=(system::MAX_SEARCH) placeholder=(words::SEARCH_EXAMPLE);
            }
            div.logs-field {
                label for="sys-least" { (words::LEAST) }
                select.text-input #sys-least name="least" {
                    @for (key, label) in [("", words::LEAST_ALL), ("warnings", words::LEAST_WARNINGS), ("errors", words::LEAST_ERRORS)] {
                        option value=(key) selected[key == shown.least_key()] { (label) }
                    }
                }
            }
            div.logs-field {
                label for="sys-service" { (words::SERVICE) }
                input.text-input #sys-service type="text" name="service" value=(shown.service) maxlength=(system::MAX_UNIT) placeholder=(words::SERVICE_ALL) list="sys-services" autocomplete="off" spellcheck="false";
                datalist #sys-services { @for name in services(asked) { option value=(name) {} } }
            }
            div.logs-field {
                label for="sys-time" { (words::TIME) }
                select.text-input #sys-time name="time" {
                    @for (key, _, label) in words::RANGES { option value=(key) selected[key == shown.range().0] { (label) } }
                }
            }
            button.button type="submit" { (words::APPLY) }
            @if asked.is_ok() {
                @if shown.before.is_empty() {
                    button.button.button-secondary #sys-follow type="button" hidden data-on=(words::FOLLOWING) aria-pressed="false" {
                        (icon("activity")) (' ') span { (words::FOLLOW) }
                    }
                }
                a.button.button-secondary href=([source.as_str(), "&part=file"].concat()) { (icon("download")) (' ') (words::DOWNLOAD) }
            }
        }
        @match asked {
            Err(why) => p.notice.notice-important role="status" { (why) },
            Ok(page) => {
                div #sys-chart data-source=([source.as_str(), "&part=chart"].concat()) data-failed=(words::CHART_FAILED) hidden {
                    p.hint { (words::CHART_WAIT) }
                }
                p.notice.notice-important #sys-stopped role="status" hidden { (words::FOLLOW_STOPPED) }
                @if !shown.before.is_empty() { p { a href=(base) { (words::NEWEST) } } }
                p.empty-what #sys-none hidden[!page.lines.is_empty()] { (words::NONE) }
                (list(machine, shown, page, at, zone))
                @if page.more {
                    p { a.button.button-secondary #sys-older href=([base.as_str(), "&before=", &percent_encode(&page.oldest)].concat())
                        data-source=([source.as_str(), "&part=lines&before="].concat()) { (words::OLDER) } }
                }
                p.hint { (words::PRIVATE) }
                script src=(crate::web::assets::HOST_SYSTEM_SCRIPT_PATH) defer {}
            }
        }
    }
}

/// The services named on the page, for the box's suggestions.
fn services(asked: &Result<JournalPage, String>) -> Vec<String> {
    let mut names: std::collections::BTreeSet<String> = asked
        .iter()
        .flat_map(|page| page.lines.iter())
        .map(|line| line.unit.clone())
        .filter(|unit| !unit.is_empty())
        .collect();
    names.insert(system::KERNEL.to_string());
    names.into_iter().collect()
}

fn told(at_us: i64, zone: &TimeZone, format: &str) -> String {
    jiff::Timestamp::from_microsecond(at_us)
        .map(|at| {
            at.to_zoned_datetime(zone.clone())
                .strftime(format)
                .to_string()
        })
        .unwrap_or_default()
}

/// The lines, newest first, with a heading for each day. The page's script
/// reads the same list from [`part`] and joins it on.
fn list(machine: &Machine, shown: &Shown, page: &JournalPage, at: i64, zone: &TimeZone) -> Markup {
    let one_service = |line: &JournalLine| {
        let choice = Shown {
            service: line.unit.clone(),
            before: String::new(),
            ..shown.clone()
        };
        [tab_address(&machine.id, Tab::System), choice.query()].concat()
    };
    let mut day = String::new();
    let rows: Vec<(Option<String>, &JournalLine)> = page
        .lines
        .iter()
        .map(|line| {
            let key = told(line.at_us, zone, bits::DAY_KEY);
            let heading = (key != day).then(|| key.clone());
            day = key;
            (heading, line)
        })
        .collect();
    html! {
        ol.sys-lines #sys-lines data-newest=(page.newest) data-oldest=(page.oldest) data-more=(page.more) data-at=(at) {
            @for (heading, line) in rows {
                @if let Some(key) = heading { li.sys-day data-day=(key) { (told(line.at_us, zone, bits::DAY)) } }
                li {
                    time { (told(line.at_us, zone, crate::web::logs_bits::CLOCK_TIME)) }
                    span class=(bits::level_class(line.level)) { (words::level(line.level)) }
                    span.sys-who {
                        @if line.unit.is_empty() { bdi { (line.who) } }
                        @else { a href=(one_service(line)) title=(line.unit) { bdi { (line.who) } } }
                    }
                    span.sys-text { bdi { (line.text) } }
                }
            }
        }
    }
}

/// The chart: all messages, with warnings and errors in front.
pub fn chart(shown: &Shown, counted: &Bars, zone: &TimeZone) -> Markup {
    const HEIGHT: u64 = 40;
    let most = counted
        .bars
        .iter()
        .map(|bar| {
            if counted.problems_only {
                bar.warnings + bar.errors
            } else {
                bar.all
            }
        })
        .max()
        .unwrap_or(0)
        .max(1);
    let tall = |count: u32| -> u64 {
        let height = u64::from(count) * HEIGHT / u64::from(most);
        if count > 0 {
            height.clamp(1, HEIGHT)
        } else {
            0
        }
    };
    let sum = |pick: fn(&system::Bar) -> u32| -> u64 {
        counted.bars.iter().map(|bar| u64::from(pick(bar))).sum()
    };
    let title = words::chart_title(
        shown.range().2,
        sum(|bar| bar.errors),
        sum(|bar| bar.warnings),
    );
    let count = i64::try_from(counted.bars.len()).unwrap_or(1).max(1);
    let step = (counted.until - counted.since) / count;
    let bars: Vec<(usize, String, &system::Bar)> = counted
        .bars
        .iter()
        .enumerate()
        .map(|(n, bar)| {
            let from = counted.since + step * i64::try_from(n).unwrap_or(0);
            (n * 10, machines::words::stamp(from, zone), bar)
        })
        .collect();
    html! {
        section.card.sys-chart {
            h2 { (title) }
            svg viewBox=(crate::web::logs_bits::chart_box(counted.bars.len() * 10, HEIGHT)) preserveAspectRatio="none" role="img" aria-label=(title) {
                @for (x, from, bar) in bars {
                    @let problems = tall(bar.warnings + bar.errors);
                    g {
                        title { (words::bar(&from, bar.all, bar.warnings, bar.errors)) }
                        rect.sys-bar-space x=(x) y="0" width="10" height=(HEIGHT) {}
                        @if !counted.problems_only { rect.sys-bar x=(x + 1) y=(HEIGHT - tall(bar.all)) width="8" height=(tall(bar.all)) {} }
                        rect.sys-bar-warnings x=(x + 1) y=(HEIGHT - problems) width="8" height=(problems) {}
                        rect.sys-bar-errors x=(x + 1) y=(HEIGHT - tall(bar.errors)) width="8" height=(tall(bar.errors)) {}
                    }
                }
            }
            @if counted.cut { p.hint { (words::CHART_CUT) } }
            @else if counted.problems_only && shown.least == Least::Everything { p.hint { (words::CHART_PROBLEMS_ONLY) } }
        }
    }
}

fn fragment(inside: &Markup) -> Response {
    (
        [(CACHE_CONTROL, "no-store")],
        axum::response::Html(inside.0.clone()),
    )
        .into_response()
}

/// `GET /machines/system/logs?id=…&part=lines|chart|file`: what the tab's
/// script asks for, and the download. Kept nowhere.
pub async fn part(who: TwoStepAdminSession, context: Context) -> Response {
    // Only this site's own pages: another site can't make a host read.
    if context
        .fetch_site
        .as_deref()
        .is_some_and(|site| !matches!(site, "same-origin" | "none"))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let id = context.query.get("id").unwrap_or("").to_string();
    let lookup = id.clone();
    let found = context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await;
    let machine = match found {
        Ok(Some(machine)) => machine,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            return crate::web::pages::common::server_error(crate::auth::AuthError::Db(error));
        }
    };
    if crate::web::pages::admin_machines::owners_machine_for_co_admin(
        &context,
        who.account_id(),
        &machine.id,
    )
    .await
    .unwrap_or(true)
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let zone = Ui::current().time_zone.clone();
    let shown = Shown::from_query(&context.query);
    let at = now();
    let Some(filter) = shown.filter(at) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let hub = machines::Hub::new(context.state.db.clone());
    match context.query.get("part") {
        Some("chart") => match hub
            .journal_bars(&machine.id, BarsAsk { filter, bars: BARS })
            .await
        {
            Ok(bars) => fragment(&chart(&shown, &bars, &zone)),
            Err(_) => StatusCode::BAD_GATEWAY.into_response(),
        },
        Some("file") => file(&hub, &machine, &shown, filter, at, &zone).await,
        _ => {
            let after = context
                .query
                .get("after")
                .filter(|cursor| system::cursor_ok(cursor))
                .unwrap_or("");
            // The live view of a page that had no lines yet: from when it
            // was opened.
            let from = context
                .query
                .get("from")
                .and_then(|from| from.parse::<i64>().ok())
                .filter(|from| *from > filter.since && *from <= at);
            let newer = !after.is_empty() || from.is_some();
            let ask = JournalAsk {
                filter: JournalFilter {
                    since: from.unwrap_or(filter.since),
                    ..filter
                },
                cursor: if newer { after } else { shown.before.as_str() }.to_string(),
                newer,
                most: MAX_LINES,
            };
            match hub.journal(&machine.id, ask).await {
                Ok(page) => fragment(&list(&machine, &shown, &page, at, &zone)),
                Err(_) => StatusCode::BAD_GATEWAY.into_response(),
            }
        }
    }
}

/// The lines as a text file: up to [`FILE_PAGES`] answers.
async fn file(
    hub: &machines::Hub,
    machine: &Machine,
    shown: &Shown,
    filter: JournalFilter,
    at: i64,
    zone: &TimeZone,
) -> Response {
    let mut lines: Vec<JournalLine> = Vec::new();
    let mut cursor = String::new();
    let mut more = true;
    for _ in 0..FILE_PAGES {
        let ask = JournalAsk {
            filter: filter.clone(),
            cursor: cursor.clone(),
            newer: false,
            most: MAX_LINES,
        };
        match hub.journal(&machine.id, ask).await {
            Ok(page) => {
                more = page.more && !page.oldest.is_empty();
                cursor = page.oldest;
                lines.extend(page.lines);
            }
            // What was read is still worth having; the file says it is not all.
            Err(_) if !lines.is_empty() => break,
            Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
        }
        if !more {
            break;
        }
    }
    let mut text = words::file_head(&machine.name, shown.range().2, lines.len(), more);
    text.push('\n');
    for line in &lines {
        for piece in [
            told(line.at_us, zone, crate::web::logs_bits::LINE_TIME).as_str(),
            words::level(line.level),
            line.who.as_str(),
        ] {
            text.push_str(piece);
            text.push(' ');
        }
        text.push_str(&line.text);
        text.push('\n');
    }
    let name = bits::file_name(
        &machine.name,
        &told(
            at * 1_000_000,
            &TimeZone::UTC,
            crate::web::logs_bits::FILE_TIME,
        ),
    );
    (
        [
            (CONTENT_TYPE, crate::web::logs_bits::TEXT_PLAIN.to_string()),
            (
                CONTENT_DISPOSITION,
                crate::web::logs_bits::attachment(&name),
            ),
            (CACHE_CONTROL, "no-store".to_string()),
        ],
        text,
    )
        .into_response()
}

#[cfg(test)]
#[path = "../machines_system_tests.rs"]
mod tests;
