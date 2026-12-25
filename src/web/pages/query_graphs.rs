//! Status, Graphs: what a connected Prometheus or Grafana keeps, drawn from
//! a typed query or a picked panel, saved, and put on a dashboard (0.0.6).

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, AuthError, TwoStepAdminSession};
use crate::connections::AppConnection;
use crate::dashboards::graph_words as words;
use crate::dashboards::query_graphs::{self, MOST_NAME, QueryGraph, RANGES, range};
use crate::dashboards::{Dashboard, DashboardId};
use crate::integrations::queries::{self, Drawn, Picks, Shown, Trouble};
use crate::integrations::{Integration, registry};
use crate::machines::range::Range;
use crate::web::form::encode_value;
use crate::web::pages::common::{
    ADMIN_CONNECTIONS, ADMIN_STATUS_GRAPH_PUT, ADMIN_STATUS_GRAPH_REMOVE, ADMIN_STATUS_GRAPH_SAVE,
    ADMIN_STATUS_GRAPHS, answer, redirect, server_error,
};
use crate::web::pages::dashboard_graph::top;
use crate::web::pages::dashboards::dashboard_url;
use crate::web::pages::monitor::status_tabs;
use crate::web::pieces::chart::{self, Chart, Series, Unit};
use crate::web::pieces::chips::empty;
use crate::web::pieces::tabs::{Choice, choice};
use crate::web::text::Text;
use crate::web::ui::{PageHead, Ui, hidden_field, page, page_head};
use crate::web::{Context, Posted, now};
use crate::widgets::Problem;

/// The most names listed at once.
const MOST_LISTED: usize = 200;
const NEW: &str = "new";
const SAVED: &str = "saved";
const PUT: &str = "put";
const REMOVED: &str = "removed";
const REFUSED: &str = "refused";

/// The choice between Bottleship's own readings, each saved graph and a new
/// one. `current`: `None` for its own, 0 for a new one.
pub fn chips(saved: &[QueryGraph], current: Option<i64>) -> Markup {
    let link = |id: &str| [ADMIN_STATUS_GRAPHS, "?graph=", id].concat();
    let mut all = vec![Choice {
        href: ADMIN_STATUS_GRAPHS.to_string(),
        label: words::OWN,
        count: None,
        chosen: current.is_none(),
    }];
    all.extend(saved.iter().map(|one| Choice {
        href: link(&one.id.to_string()),
        label: &one.name,
        count: None,
        chosen: current == Some(one.id),
    }));
    all.push(Choice {
        href: link(NEW),
        label: words::NEW,
        count: None,
        chosen: current == Some(0),
    });
    choice(words::CHIPS, &all)
}

/// What the page is asked to draw.
struct Asked {
    /// 0 for a new one.
    id: i64,
    name: String,
    connection: i64,
    query: String,
    span: Range,
    shown: Shown,
}

impl Asked {
    /// Its address, so that it can be reloaded, kept or sent on.
    fn link(&self) -> String {
        let id = if self.id == 0 {
            NEW.to_string()
        } else {
            self.id.to_string()
        };
        [
            ADMIN_STATUS_GRAPHS,
            "?graph=",
            &id,
            "&from=",
            &self.connection.to_string(),
            "&time=",
            self.span.key(),
            "&as=",
            self.shown.key(),
            "&q=",
            &encode_value(&self.query),
        ]
        .concat()
    }
}

/// `GET /admin/monitor/graphs?graph=`: a saved graph, or `new`.
pub async fn show(who: &AdminSession, context: &Context) -> Response {
    let found = context
        .state
        .db
        .read(|db| {
            let on: Vec<Integration> = registry::available(db)?
                .into_iter()
                .filter(|one| one.on && queries::can_ask(&one.integration.key))
                .map(|one| one.integration)
                .collect();
            Ok((query_graphs::list(db)?, on))
        })
        .await;
    let (saved, on) = match found {
        Ok(found) => found,
        Err(error) => return server_error(AuthError::Db(error)),
    };
    let connections: Vec<AppConnection> = match context.state.connections().list().await {
        Err(error) => return server_error(error),
        Ok(all) => all
            .into_iter()
            .filter(|one| on.iter().any(|app| app.key == one.kind))
            .collect(),
    };
    let word = |name: &str| context.query.get(name);
    let id: i64 = word("graph").and_then(|id| id.parse().ok()).unwrap_or(0);
    let before = saved.iter().find(|one| one.id == id);
    if id != 0 && before.is_none() {
        return redirect(ADMIN_STATUS_GRAPHS);
    }
    let asked = Asked {
        id,
        name: before.map(|one| one.name.clone()).unwrap_or_default(),
        connection: word("from")
            .and_then(|id| id.parse().ok())
            .or(before.map(|one| one.connection))
            .unwrap_or(0),
        query: word("q")
            .map(str::to_string)
            .or(before.map(|one| one.query.clone()))
            .unwrap_or_default(),
        span: match (word("time"), before) {
            (Some(key), _) => range(key),
            (None, Some(one)) => one.span,
            (None, None) => Range::Day,
        },
        shown: word("as")
            .and_then(Shown::from_key)
            .or(before.map(|one| one.shown))
            .unwrap_or(Shown::Number),
    };
    let ui = Ui::current();
    let from = connections
        .iter()
        .find(|one| one.id == asked.connection)
        .or(connections.first());
    // Something is drawn, so it can be kept, and on which dashboards.
    let mut drawn_now = false;
    let mut dashboards = Vec::new();
    let body = match from {
        None => html! {
            (empty(words::NONE, words::NONE_HOW))
            p { a.button href=(ADMIN_CONNECTIONS) { (words::NONE_LINK) } }
        },
        Some(from) => {
            let mut asked = Asked {
                connection: from.id,
                ..asked
            };
            let app = on.iter().find(|app| app.key == from.kind);
            let picking = word("pick").is_some();
            let result = if picking {
                match picked(context, from, app, word("board")).await {
                    Err(error) => return server_error(error),
                    Ok(Err(trouble)) => told(&ui, from, &trouble),
                    Ok(Ok(picks)) => pick_list(
                        &asked,
                        &picks,
                        word("find").unwrap_or("").trim(),
                        word("board"),
                    ),
                }
            } else if asked.query.trim().is_empty() {
                html! {}
            } else {
                let at = now();
                match drawn(context, from, app, &asked, at).await {
                    Err(error) => return server_error(error),
                    Ok(Err(trouble)) => told(&ui, from, &trouble),
                    Ok(Ok(drawn)) => {
                        dashboards = match context.dashboards().all(who).await {
                            Err(error) => return server_error(error),
                            Ok(all) => all,
                        };
                        drawn_now = true;
                        let shown = picture(from, &asked, &drawn, at);
                        // A panel is saved under its own name unless another is typed.
                        if asked.name.is_empty() {
                            let title = drawn.title.unwrap_or_default();
                            asked.name = title.chars().take(MOST_NAME).collect();
                        }
                        shown
                    }
                }
            };
            html! {
                (question(&asked, &connections))
                (result)
                @if !picking && (asked.id != 0 || drawn_now) {
                    (keep(&asked, &dashboards))
                }
            }
        }
    };
    let main = html! {
        (page_head(&ui, &ui.t(Text::MonitorTitle), PageHead::lead(words::LEAD)))
        (status_tabs(&ui, ADMIN_STATUS_GRAPHS, &[]))
        (chips(&saved, Some(id)))
        (notice(context))
        (body)
    };
    page(&ui, Text::MonitorTitle, false, main)
}

/// What came of saving, putting or removing one.
pub fn notice(context: &Context) -> Markup {
    let word = |name: &str| context.query.get(name);
    let (said, bad) = match word("notice") {
        Some(SAVED) => (words::SAVED, false),
        Some(PUT) => (words::PUT_DONE, false),
        Some(REMOVED) => (words::REMOVED, false),
        Some(REFUSED) => (words::REFUSED, true),
        _ => return html! {},
    };
    let board = word("on").and_then(|id| id.parse().ok());
    let narrowed = word("narrowed").and_then(|count| count.parse::<usize>().ok());
    html! {
        p.notice.notice-important[bad] role="status" {
            (said)
            @if let Some(board) = board {
                (' ') a href=(dashboard_url(DashboardId::new(board))) { (words::PUT_OPEN) }
            }
        }
        @if let Some(items) = narrowed.filter(|items| *items > 0) {
            p.notice.notice-important role="status" { (words::narrowed(items)) }
        }
    }
}

/// The form: where from, what, how long, and how it is read.
fn question(asked: &Asked, connections: &[AppConnection]) -> Markup {
    html! {
        section.card.graph-ask {
            form method="get" action=(ADMIN_STATUS_GRAPHS) autocomplete="off" {
                (graph_field(asked))
                label {
                    span { (words::FROM) }
                    select.text-input name="from" {
                        @for one in connections {
                            option value=(one.id) selected[one.id == asked.connection] { (one.name) }
                        }
                    }
                }
                label.graph-ask-what {
                    span { (words::WHAT) }
                    input.text-input type="text" name="q" value=(asked.query) required
                        maxlength=(queries::MOST_QUERY) spellcheck="false" autocapitalize="off";
                }
                label {
                    span { (words::TIME) }
                    select.text-input name="time" {
                        @for range in RANGES {
                            option value=(range.key()) selected[range == asked.span] { (words::last(range)) }
                        }
                    }
                }
                label {
                    span { (words::SHOWN_AS) }
                    select.text-input name="as" {
                        @for shown in Shown::ALL {
                            option value=(shown.key()) selected[shown == asked.shown] { (words::shown(shown)) }
                        }
                    }
                }
                button.button type="submit" { (words::DRAW) }
            }
            p.hint {
                (words::NOT_SURE) (' ')
                a href={ (asked.link()) "&pick=1" } { (words::PICK) }
            }
        }
    }
}

fn graph_field(asked: &Asked) -> Markup {
    if asked.id == 0 {
        hidden_field("graph", NEW)
    } else {
        hidden_field("graph", &asked.id.to_string())
    }
}

type Answer<T> = Result<Result<T, Trouble>, AuthError>;

/// Asks one connection something: its address, key and certificate come
/// from where they are kept.
macro_rules! with_app {
    ($context:expr, $from:expr, $app:expr, |$integration:ident, $target:ident, $key:ident| $ask:expr) => {{
        let Some($integration) = $app else {
            return Ok(Err(Problem::Unavailable.into()));
        };
        match $context.state.connections().target($from.id).await? {
            None => Ok(Err(Problem::Unavailable.into())),
            Some((_, Err(()))) => Ok(Err(Problem::NoKey.into())),
            Some(($target, Ok(secret))) => {
                let $key = secret.as_deref();
                Ok($ask)
            }
        }
    }};
}

async fn drawn(
    context: &Context,
    from: &AppConnection,
    app: Option<&Integration>,
    asked: &Asked,
    at: i64,
) -> Answer<Drawn> {
    let Some(query) = queries::clean(&asked.query) else {
        return Ok(Err(Trouble::Said(words::QUERY_BAD.to_string())));
    };
    with_app!(context, from, app, |integration, target, key| {
        let since = at - asked.span.seconds();
        queries::draw(integration, &target, key, &query, since, at).await
    })
}

async fn picked(
    context: &Context,
    from: &AppConnection,
    app: Option<&Integration>,
    board: Option<&str>,
) -> Answer<Picks> {
    with_app!(context, from, app, |integration, target, key| {
        queries::picks(integration, &target, key, board).await
    })
}

/// Why nothing is drawn, in words.
fn told(ui: &Ui, from: &AppConnection, trouble: &Trouble) -> Markup {
    let said = match trouble {
        Trouble::App(problem) => html! {
            (ui.t(problem.text()))
            @if let Some(detail) = problem.detail() { (' ') (detail) }
        },
        Trouble::Said(said) if said == words::QUERY_BAD => html! { (said) },
        Trouble::Said(said) => html! { (words::app_said(&from.name, said)) },
        Trouble::NoPrometheus => html! { (words::NO_PROMETHEUS) },
        Trouble::NoPanel => html! { (words::NO_PANEL) },
    };
    html! { p.notice.notice-important role="alert" { (said) } }
}

/// The chart, and its lines in numbers.
fn picture(from: &AppConnection, asked: &Asked, drawn: &Drawn, at: i64) -> Markup {
    if drawn.lines.is_empty() {
        return empty(words::NOTHING, words::NOTHING_HOW);
    }
    let title = if !asked.name.is_empty() {
        asked.name.as_str()
    } else {
        drawn.title.as_deref().unwrap_or(&asked.query)
    };
    let lines: Vec<(&str, Vec<(i64, f64)>)> = drawn
        .lines
        .iter()
        .map(|line| {
            let label = if line.label.is_empty() {
                title
            } else {
                line.label.as_str()
            };
            let times = asked.shown.times();
            let points = line.points.iter().map(|(at, v)| (*at, v * times)).collect();
            (label, points)
        })
        .collect();
    let values = lines.iter().flat_map(|(_, points)| points);
    let unit = asked
        .shown
        .unit()
        .for_values(values.map(|(_, value)| *value));
    html! {
        div.graph-drawn { (chart::group(&[chart::card(&Chart {
            title,
            subtitle: &from.name,
            unit,
            series: lines.iter().map(|(label, points)| Series { label, points: points.clone() }).collect(),
            from: at - asked.span.seconds(),
            to: at,
            top: top(unit, true),
            low: false,
        })])) }
        section.card.graph-lines {
            h2 { (words::LINES) }
            @if drawn.found > drawn.lines.len() {
                p.hint { (words::most_lines(drawn.lines.len(), drawn.found)) }
            }
            (table(&lines, unit))
        }
    }
}

fn table(lines: &[(&str, Vec<(i64, f64)>)], unit: Unit) -> Markup {
    html! {
        div.table-wrap {
            table {
                thead {
                    tr {
                        th scope="col" { (words::COL_NAME) }
                        th.number scope="col" { (words::COL_NOW) }
                        th.number scope="col" { (words::COL_AVERAGE) }
                        th.number scope="col" { (words::COL_LOWEST) }
                        th.number scope="col" { (words::COL_HIGHEST) }
                    }
                }
                tbody {
                    @for (at, (label, points)) in lines.iter().enumerate() {
                        @let values = || points.iter().map(|(_, value)| *value);
                        tr {
                            th scope="row" { (chart::key_apart(at)) (label) }
                            td.number { (unit.say(values().next_back().unwrap_or_default())) }
                            td.number { (unit.say(queries::average(points))) }
                            td.number { (unit.say(values().fold(f64::MAX, f64::min))) }
                            td.number { (unit.say(values().fold(f64::MIN, f64::max))) }
                        }
                    }
                }
            }
        }
    }
}

/// Saving it, putting it on a dashboard, removing it.
fn keep(asked: &Asked, dashboards: &[Dashboard]) -> Markup {
    html! {
        section.card.graph-keep {
            h2 { (words::KEEP) }
            @if !asked.query.trim().is_empty() {
                form method="post" action=(ADMIN_STATUS_GRAPH_SAVE) autocomplete="off" {
                    (graph_field(asked))
                    (hidden_field("from", &asked.connection.to_string()))
                    (hidden_field("q", &asked.query))
                    (hidden_field("time", asked.span.key()))
                    (hidden_field("as", asked.shown.key()))
                    label {
                        span { (words::NAME) }
                        input.text-input type="text" name="name" value=(asked.name) required maxlength=(MOST_NAME);
                    }
                    button.button type="submit" { (words::SAVE) }
                    @if !dashboards.is_empty() {
                        label {
                            span { (words::DASHBOARD) }
                            select.text-input name="board" {
                                @for one in dashboards {
                                    option value=(one.id.get()) { (one.name) }
                                }
                            }
                        }
                        button.button.button-secondary type="submit" formaction=(ADMIN_STATUS_GRAPH_PUT) { (words::PUT) }
                    }
                }
                @if !dashboards.is_empty() { p.hint { (words::PUT_HINT) } }
            }
            @if asked.id != 0 {
                form method="post" action=(ADMIN_STATUS_GRAPH_REMOVE) {
                    (hidden_field("id", &asked.id.to_string()))
                    button.button.button-danger type="submit" { (words::REMOVE) }
                }
            }
        }
    }
}

/// What there is to pick from: dashboards, then names or panels.
fn pick_list(asked: &Asked, picks: &Picks, find: &str, board: Option<&str>) -> Markup {
    let wanted = find.to_lowercase();
    let is = |text: &str| wanted.is_empty() || text.to_lowercase().contains(&wanted);
    let names: Vec<_> = picks
        .names
        .iter()
        .filter(|one| is(&one.name) || is(&one.about))
        .collect();
    let boards: Vec<_> = picks.boards.iter().filter(|one| is(&one.name)).collect();
    let here = [&asked.link(), "&pick=1"].concat();
    html! {
        section.card.graph-picks {
            h2 { (words::PICK_TITLE) }
            @if board.is_some() { p { a href=(here) { (words::PICK_BACK) } } }
            form.list-search method="get" action=(ADMIN_STATUS_GRAPHS) {
                (graph_field(asked))
                (hidden_field("from", &asked.connection.to_string()))
                (hidden_field("time", asked.span.key()))
                (hidden_field("as", asked.shown.key()))
                (hidden_field("q", &asked.query))
                (hidden_field("pick", "1"))
                @if let Some(board) = board { (hidden_field("board", board)) }
                label.visually-hidden for="graph-find" { (words::PICK_FIND) }
                input.text-input #graph-find type="search" name="find" value=(find) placeholder=(words::PICK_FIND);
                button.button.button-secondary type="submit" { (words::PICK_SEARCH) }
            }
            @if names.is_empty() && boards.is_empty() { p { (words::PICK_NONE) } }
            @if !boards.is_empty() {
                h3 { (words::PICK_BOARDS) }
                ul.graph-boards {
                    @for one in &boards {
                        li { a href={ (here) "&board=" (one.uid) } { (one.name) } }
                    }
                }
            }
            @if !names.is_empty() {
                h3 { @if board.is_some() { (words::PICK_PANELS) } @else { (words::PICK_NAMES) } }
                @if names.len() > MOST_LISTED {
                    p.hint { (words::most_names(MOST_LISTED, names.len())) }
                }
                div.table-wrap {
                    table {
                        thead {
                            tr {
                                th scope="col" { (words::COL_NAME) }
                                th scope="col" { (words::PICK_ABOUT) }
                            }
                        }
                        tbody {
                            @for one in names.iter().take(MOST_LISTED) {
                                @let link = Asked {
                                    id: asked.id,
                                    name: String::new(),
                                    connection: asked.connection,
                                    query: one.query.clone(),
                                    span: asked.span,
                                    shown: one.shown,
                                }.link();
                                tr {
                                    th scope="row" { a href=(link) { (one.name) } }
                                    td { (one.about) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

async fn save_with(who: &TwoStepAdminSession, posted: Posted, put: bool) -> Response {
    let Posted { context, answers } = posted;
    let number = |name: &str| answer(&answers, name).parse::<i64>().unwrap_or(0);
    let graph = QueryGraph {
        id: number("graph"),
        name: answer(&answers, "name").to_string(),
        connection: number("from"),
        query: answer(&answers, "q").to_string(),
        span: range(answer(&answers, "time")),
        shown: Shown::from_key(answer(&answers, "as")).unwrap_or(Shown::Number),
    };
    let again = Asked {
        id: graph.id,
        name: String::new(),
        connection: graph.connection,
        query: graph.query.clone(),
        span: graph.span,
        shown: graph.shown,
    }
    .link();
    let board = put.then(|| DashboardId::new(number("board")));
    let done = context
        .dashboards()
        .save_query_graph(who, graph, board, context.from, now())
        .await;
    match done {
        Err(error) => server_error(error),
        Ok(None) => redirect(&[&again, "&notice=", REFUSED].concat()),
        Ok(Some(saved)) => {
            // One on a dashboard is asked now, not at the next beat.
            crate::widgets::read_soon();
            let on = board.map(|board| ["&on=", &board.get().to_string()].concat());
            redirect(
                &[
                    ADMIN_STATUS_GRAPHS,
                    "?graph=",
                    &saved.id.to_string(),
                    "&notice=",
                    if put { PUT } else { SAVED },
                    "&narrowed=",
                    &saved.narrowed.to_string(),
                    on.as_deref().unwrap_or(""),
                ]
                .concat(),
            )
        }
    }
}

/// `POST /admin/monitor/graphs/save`.
pub async fn save(who: TwoStepAdminSession, posted: Posted) -> Response {
    save_with(&who, posted, false).await
}

/// `POST /admin/monitor/graphs/put`: saved, and a new item on a dashboard.
pub async fn put(who: TwoStepAdminSession, posted: Posted) -> Response {
    save_with(&who, posted, true).await
}

/// `POST /admin/monitor/graphs/remove`.
pub async fn remove(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").parse().unwrap_or(0);
    match context
        .dashboards()
        .remove_query_graph(&who, id, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect(&[ADMIN_STATUS_GRAPHS, "?notice=", REMOVED].concat()),
    }
}
