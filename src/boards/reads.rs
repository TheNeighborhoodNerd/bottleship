//! Board items that show what connected apps say (step 48, 64e): weather,
//! news feeds and the calendar. An item's options name app connections; the
//! connection holds the address and the key, so nothing secret is on a board.
//!
//! Each connection is read once on its own timer (`crate::widgets`) and every
//! item that names it shows the same answer. Choosing a connection needs an
//! admin signed in with two-factor, as adding a widget does.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value};

use super::widgets::{self, Definition, OptionKind, OptionRefused};
use crate::auth::WidgetSealer;
use crate::integrations::Login;
use crate::widgets::{Line, Look, Problem, Service};

/// The option that names an item's connections.
pub const CONNECTIONS: &str = "connections";

/// Most lines kept of one answer.
const MAX_VIEW_LINES: usize = 60;

/// The view whose numbers are kept for graph items.
pub const GRAPH_VIEW: &str = "graph";

/// What an item of this kind asks its connections for: the views of their
/// integrations, `""` being their tiles' own lines.
pub fn views_of(kind: &str, options: &Map<String, Value>) -> Vec<&'static str> {
    match kind {
        "downloads" => vec!["downloads"],
        "graph" => vec![GRAPH_VIEW],
        // The library's counts first, when asked for, then the server's own
        // lines (what is playing).
        "mediaserver" if flag(options, "showLibrary", false) => vec!["library", ""],
        "mediaserver" => vec![""],
        "latest" => vec!["latest"],
        // GeoMetrikks: one window, as the item chose.
        "visitormap" => vec![match options.get("window").and_then(Value::as_str) {
            Some("week") => "visitors_7d",
            Some("month") => "visitors_30d",
            _ => "visitors_24h",
        }],
        "dnshole" => vec!["blocking", ""],
        "mediamissing" => [("showQueued", "queue"), ("showMissing", "missing")]
            .into_iter()
            .filter(|(key, _)| flag(options, key, true))
            .map(|(_, view)| view)
            .collect(),
        // The index always (so never nothing), then what is switched on.
        "airquality" => {
            let index = match options.get("aqiStandard").and_then(Value::as_str) {
                Some("european") => "eu",
                Some("us") => "us",
                _ => "aqi",
            };
            std::iter::once(index)
                .chain(
                    [
                        ("showUv", "uv"),
                        ("showPollutants", "pollutants"),
                        ("showPollen", "pollen"),
                    ]
                    .into_iter()
                    .filter(|(key, _)| flag(options, key, true))
                    .map(|(_, view)| view),
                )
                .collect()
        }
        _ => vec![""],
    }
}

/// Views an item asks all its apps for that only some have. An app without
/// one isn't asked: asking would read as "unavailable" and hide that nothing
/// is playing (Plex has no library counts).
pub const OPTIONAL_VIEWS: [&str; 1] = ["library"];

/// The connections an item's options name.
pub fn chosen(options: &Map<String, Value>) -> Vec<i64> {
    options
        .get(CONNECTIONS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_i64)
        .collect()
}

/// What checking newly chosen connections found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewChoice {
    /// Nothing new, or all of it fine. `private`: one of the new ones shows
    /// things kept to admins unless an admin says otherwise.
    Fine {
        private: bool,
    },
    Refused(OptionRefused),
}

/// Checks the connections `options` names that `before` didn't: each must
/// exist and be an app this kind shows, and the admin must have two-factor.
pub fn check_new(
    db: &Connection,
    definition: &Definition,
    options: &Map<String, Value>,
    before: &[i64],
    two_step: bool,
) -> rusqlite::Result<NewChoice> {
    let label = definition
        .options
        .iter()
        .find(|spec| {
            matches!(
                spec.kind,
                OptionKind::Connections { .. } | OptionKind::Readings { .. }
            )
        })
        .map_or("", |spec| spec.label);
    let mut private = false;
    let shows_private = shows_private(definition.kind);
    for id in chosen(options) {
        if before.contains(&id) {
            continue;
        }
        if !two_step {
            return Ok(NewChoice::Refused(OptionRefused::NeedsTwoStep { label }));
        }
        match kind_of(db, id)? {
            Some(kind) if definition.shows(&kind) => {
                // What a plugin's app shows isn't known here, so its items
                // start admins-only too; an admin can open them up.
                private |= shows_private
                    || crate::integrations::private_by_default(&kind)
                    || !widgets::APP_NEWS_APPS.contains(&kind.as_str());
            }
            _ => return Ok(NewChoice::Refused(OptionRefused::NotThatApp { label })),
        }
    }
    Ok(NewChoice::Fine { private })
}

/// The same for the graphs saved on the Graphs page: a newly chosen one
/// needs two-factor, as its connection does, and is kept to admins.
pub fn check_new_graphs(
    definition: &Definition,
    options: &Map<String, Value>,
    before: &Map<String, Value>,
    two_step: bool,
) -> NewChoice {
    if definition.kind != "graph" || !crate::dashboards::query_graphs::newly_chosen(options, before)
    {
        return NewChoice::Fine { private: false };
    }
    if two_step {
        return NewChoice::Fine { private: true };
    }
    NewChoice::Refused(OptionRefused::NeedsTwoStep {
        label: definition.options.first().map_or("", |spec| spec.label),
    })
}

/// Items that show more than their apps' own tiles do, so they start with
/// admins only: what is downloaded by name, and who plays what (Decided by
/// Claude, 2026-11-25: an admin can open them up, a leak can't be undone).
pub fn shows_private(kind: &str) -> bool {
    matches!(
        kind,
        "cameras" | "downloads" | "mediaserver" | "visitormap" | "graph"
    )
}

/// Items of Bottleship's own data (no connection) that start admins-only.
pub fn local_starts_private(kind: &str) -> bool {
    matches!(
        kind,
        "checks" | "machines" | "containers" | "alerts" | "graph"
    )
}

fn kind_of(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT kind FROM app_connections WHERE id = ?1",
        [id],
        |row| row.get(0),
    )
    .optional()
}

/// The connections an item of this kind may choose: number and name.
pub fn choices(db: &Connection, kind: &str) -> rusqlite::Result<Vec<(i64, String)>> {
    let Some(definition) = widgets::definition(kind) else {
        return Ok(Vec::new());
    };
    let rows: Vec<(i64, String, String)> = db
        .prepare("SELECT id, name, kind FROM app_connections ORDER BY name COLLATE NOCASE, id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .filter(|(_, _, kind)| definition.shows(kind))
        .map(|(id, name, _)| (id, name))
        .collect())
}

/// How many board items show this connection.
pub fn uses(db: &Connection, connection: i64) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT (SELECT COUNT(*) FROM tiles t, json_each(t.options, '$.connections') one
                  WHERE json_type(t.options, '$.connections') = 'array' AND one.value = ?1)
              + (SELECT COUNT(*) FROM query_graphs WHERE connection_id = ?1)",
        [connection],
        |row| row.get(0),
    )
}

/// What one connection last said, for an item that names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// Which connection, and its address now: where its pictures were
    /// fetched from (widget faces, part 4).
    pub connection: i64,
    pub address: String,
    pub name: String,
    pub view: &'static str,
    /// `None` until the first answer.
    pub lines: Option<Vec<Line>>,
    pub problem: Option<Problem>,
    /// The app turned Bottleship away for want of a login and none is saved:
    /// what it needs.
    pub missing: Option<Login>,
    /// When it was last tried (`None` until the first try).
    pub fetched_at: Option<i64>,
}

/// What the connections an item names last said, in its order. One that is
/// gone, or is another app than this kind shows, is left out.
pub fn of_item(
    db: &Connection,
    kind: &str,
    options: &Map<String, Value>,
) -> rusqlite::Result<Vec<Read>> {
    let Some(definition) = widgets::definition(kind) else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    let mut read = db.prepare(
        // An answer from before the connection was pointed elsewhere isn't
        // shown as the new app's.
        "SELECT c.name, c.kind, r.result, r.problem, c.address, r.fetched_at, c.secret IS NULL
         FROM app_connections c
         LEFT JOIN connection_reads r
           ON r.connection_id = c.id AND r.view = ?2 AND r.kind = c.kind
              AND r.address = c.address
         WHERE c.id = ?1",
    )?;
    for id in chosen(options) {
        for view in views_of(kind, options) {
            type Row = (
                String,
                String,
                Option<String>,
                Option<String>,
                String,
                Option<i64>,
                bool,
            );
            let row: Option<Row> = read
                .query_row((id, view), |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                })
                .optional()?;
            if let Some((name, app, result, problem, address, fetched_at, keyless)) = row
                && definition.shows(&app)
            {
                let lines = result.as_deref().map(|stored| {
                    let mut lines = crate::widgets::from_stored_up_to(stored, MAX_VIEW_LINES);
                    // Each picture named by this connection's key.
                    for line in &mut lines {
                        line.picture_key = line
                            .picture
                            .as_deref()
                            .map(|path| crate::boards::line_pictures::key(id, &address, path));
                        // Whole, for an admin to open: the connection's address, then the path.
                        line.link = line
                            .link
                            .take()
                            .map(|path| [address.trim_end_matches('/'), path.as_str()].concat());
                    }
                    lines
                });
                let problem = problem.as_deref().map(Problem::from_stored);
                let missing = if keyless && problem == Some(Problem::NoKey) {
                    crate::integrations::registry::find(db, &app)?.and_then(|found| found.login())
                } else {
                    None
                };
                found.push(Read {
                    connection: id,
                    address,
                    name,
                    view,
                    lines,
                    problem,
                    missing,
                    fetched_at,
                });
            }
        }
    }
    Ok(found)
}

/// One connection to read.
pub struct Job {
    pub connection: i64,
    pub view: String,
    pub service: Service,
    /// As stored: an answer is kept only while the connection is still here.
    pub address: String,
    pub target: crate::widgets::apps::Target,
    pub secret: Result<Option<String>, ()>,
    pub integration: Option<crate::integrations::Integration>,
    pub fetched_at: Option<i64>,
    /// Some item showing this read draws pictures (the rich face), so its
    /// lines' pictures are fetched with it (widget faces, part 4).
    pub pictures: bool,
}

/// Every connection some board item names, with its key opened. Answers of
/// connections no item names any more are forgotten.
pub fn jobs(db: &Connection, sealer: &WidgetSealer) -> rusqlite::Result<Vec<Job>> {
    let items: Vec<(String, String)> = db
        .prepare(
            "SELECT kind, options FROM tiles WHERE json_type(options, '$.connections') = 'array'",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut wanted: Vec<(i64, &'static str, &'static Definition)> = Vec::new();
    let mut with_pictures: Vec<(i64, &'static str)> = Vec::new();
    for (kind, options) in &items {
        let Some(definition) = widgets::definition(kind) else {
            continue;
        };
        if let Ok(Value::Object(options)) = serde_json::from_str(options) {
            let pictures = widgets::shows_pictures(kind, &options);
            for id in chosen(&options) {
                for view in views_of(kind, &options) {
                    wanted.push((id, view, definition));
                    if pictures {
                        with_pictures.push((id, view));
                    }
                }
            }
        }
    }
    let kept: Vec<(i64, String)> = db
        .prepare("SELECT connection_id, view FROM connection_reads")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, view) in kept {
        let still = wanted
            .iter()
            .any(|(wanted, its, _)| *wanted == id && *its == view);
        if !still {
            db.execute(
                "DELETE FROM connection_reads WHERE connection_id = ?1 AND view = ?2",
                (id, &view),
            )?;
        }
    }
    // Only the numbers a graph still shows are kept.
    let graphed: Vec<i64> = wanted
        .iter()
        .filter(|(_, view, _)| *view == GRAPH_VIEW)
        .map(|(id, _, _)| *id)
        .collect();
    crate::dashboards::graph::forget_others(db, &graphed)?;
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let available = crate::integrations::registry::available(db)?;
    let mut jobs: Vec<Job> = Vec::new();
    for (id, view, definition) in wanted {
        if jobs
            .iter()
            .any(|job| job.connection == id && job.view == view)
        {
            continue;
        }
        let row: Option<(String, String, Option<i64>)> = db
            .query_row(
                "SELECT c.kind, c.address, r.fetched_at FROM app_connections c
                 LEFT JOIN connection_reads r
                   ON r.connection_id = c.id AND r.view = ?2 AND r.kind = c.kind
                      AND r.address = c.address
                 WHERE c.id = ?1",
                (id, view),
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((kind, address, fetched_at)) = row else {
            continue;
        };
        if !definition.shows(&kind) {
            continue;
        }
        let (Some(service), Some((target, secret))) = (
            Service::from_key(&kind),
            crate::connections::target(db, sealer, id)?,
        ) else {
            continue;
        };
        let integration = available
            .iter()
            .find(|item| item.on && item.integration.key == kind)
            .map(|item| item.integration.clone());
        let has = |name: &str| {
            integration
                .as_ref()
                .is_some_and(|integration| integration.views.contains_key(name))
        };
        if OPTIONAL_VIEWS.contains(&view) && !has(view) {
            continue;
        }
        jobs.push(Job {
            connection: id,
            view: view.to_string(),
            service,
            address,
            target,
            secret,
            integration,
            fetched_at,
            pictures: with_pictures.contains(&(id, view)),
        });
    }
    Ok(jobs)
}

/// What reading a connection found: which, as what and where it was asked.
pub struct Found {
    pub connection: i64,
    pub view: String,
    pub service: Service,
    pub address: String,
    pub result: Result<Vec<Line>, Problem>,
    /// The graph view's numbers, by name.
    pub numbers: Vec<(String, f64)>,
}

/// Keeps what a connection said, while it is still that app at that
/// address. A failed try keeps the last lines, unless the integration is
/// switched off or gone.
pub fn record(db: &Connection, found: &Found, now: i64) -> rusqlite::Result<()> {
    let (result, problem) = match &found.result {
        Ok(lines) => (
            Some(crate::widgets::to_stored_up_to(lines, MAX_VIEW_LINES)),
            None,
        ),
        Err(problem) => (None, Some(problem.to_stored())),
    };
    let forget = matches!(found.result, Err(Problem::Unavailable));
    db.execute(
        "INSERT INTO connection_reads (connection_id, view, kind, address, result, fetched_at, problem)
         SELECT id, ?8, kind, address, ?4, ?5, ?6 FROM app_connections
          WHERE id = ?1 AND kind = ?2 AND address = ?3
         ON CONFLICT (connection_id, view) DO UPDATE SET
             result = CASE
                 WHEN excluded.result IS NOT NULL OR ?7 THEN excluded.result
                 WHEN connection_reads.kind = excluded.kind
                      AND connection_reads.address = excluded.address
                 THEN connection_reads.result END,
             kind = excluded.kind, address = excluded.address,
             fetched_at = excluded.fetched_at, problem = excluded.problem",
        params![
            found.connection,
            found.service.key(),
            found.address,
            result,
            now,
            problem,
            forget,
            found.view
        ],
    )?;
    crate::dashboards::graph::keep(db, found, now)?;
    Ok(())
}

fn number(options: &Map<String, Value>, key: &str, default: usize, max: usize) -> usize {
    options
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|number| usize::try_from(number).ok())
        .unwrap_or(default)
        .clamp(1, max)
}

fn flag(options: &Map<String, Value>, key: &str, default: bool) -> bool {
    options.get(key).and_then(Value::as_bool).unwrap_or(default)
}

/// A line with where it came from before its own small words.
fn with_source(mut line: Line, source: &str) -> Line {
    line.source = source.to_string();
    let named = |sub: &str| {
        if sub.is_empty() {
            source.to_string()
        } else {
            format!("{source}: {sub}")
        }
    };
    line.sub = named(&line.sub);
    if let Some(shared) = &mut line.shared {
        shared.sub = named(&shared.sub);
    }
    line
}

/// Whether a connection's name is only the host in its address.
fn named_by_address(read: &Read) -> bool {
    crate::fetch::AppAddress::parse_connection(&read.address)
        .is_some_and(|address| address.host.eq_ignore_ascii_case(read.name.trim()))
}

/// A feeds item's lines: every feed's, newest first.
pub fn feed_lines(reads: &[Read], options: &Map<String, Value>) -> Vec<Line> {
    let named = !flag(options, "hideFeedTitle", false);
    let mut lines: Vec<Line> = reads
        .iter()
        .flat_map(|read| {
            read.lines.iter().flatten().cloned().map(move |line| {
                if !named {
                    return line;
                }
                // Named after its address (an import does): the feed's own
                // title says more. A name a person gave stays.
                let own = line.from.clone().filter(|_| named_by_address(read));
                let source = own.unwrap_or_else(|| read.name.clone());
                with_source(line, &source)
            })
        })
        .collect();
    // Without a date: after those with one, in the feed's own order.
    lines.sort_by_key(|line| std::cmp::Reverse(line.at));
    lines.truncate(number(options, "maximumAmountPosts", 10, 60));
    lines
}

/// A calendar item's lines: what comes from now on, soonest first, each
/// under its day. Something just started stays for an hour.
pub fn calendar_lines(reads: &[Read], options: &Map<String, Value>, now: i64) -> Vec<Line> {
    let named = flag(options, "showSource", true);
    let days = i64::try_from(number(options, "daysAhead", 14, 31)).unwrap_or(14);
    let until = now.saturating_add(days.saturating_mul(86_400));
    let mut lines: Vec<Line> = reads
        .iter()
        .flat_map(|read| {
            read.lines
                .iter()
                .flatten()
                // Counts ("3 in the queue") have no moment: not for a calendar.
                .filter(|line| {
                    line.at
                        .is_some_and(|at| at.saturating_add(3_600) > now && at <= until)
                })
                .cloned()
                .map(move |line| {
                    let line = line.looking(Look::Day);
                    if named {
                        with_source(line, &read.name)
                    } else {
                        line
                    }
                })
        })
        .collect();
    lines.sort_by_key(|line| line.at);
    lines.truncate(number(options, "maximumEvents", 20, 100));
    lines
}

/// A downloads item's lines: each app's own, in its order, as bars.
pub fn download_lines(reads: &[Read], options: &Map<String, Value>) -> Vec<Line> {
    let completed = flag(options, "showCompleted", true);
    let most = number(options, "limitPerIntegration", 20, 50);
    let several = reads.len() > 1;
    // Totals go last and aren't counted against the limit (widget faces).
    let mut totals: Vec<Line> = Vec::new();
    let mut rows: Vec<Line> = reads
        .iter()
        .flat_map(|read| {
            read.lines
                .iter()
                .flatten()
                .filter(|line| !line.total)
                .filter(|line| {
                    completed || !matches!(line.look, Look::Bar { value, max } if value >= max)
                })
                .take(most)
                .cloned()
                .map(move |line| {
                    if several {
                        with_source(line, &read.name)
                    } else {
                        line
                    }
                })
        })
        .collect();
    for read in reads {
        for line in read.lines.iter().flatten().filter(|line| line.total) {
            totals.push(if several {
                with_source(line.clone(), &read.name)
            } else {
                line.clone()
            });
        }
    }
    rows.extend(totals);
    rows
}

/// At most `most` lines, taken from each app in turn, in the apps' order.
fn in_turn(apps: Vec<Vec<Line>>, most: usize) -> Vec<Line> {
    let mut shares = vec![0; apps.len()];
    let mut left = most;
    while left > 0 {
        let mut gave = false;
        for (share, lines) in shares.iter_mut().zip(&apps) {
            if left > 0 && *share < lines.len() {
                *share += 1;
                left -= 1;
                gave = true;
            }
        }
        if !gave {
            break;
        }
    }
    apps.into_iter()
        .zip(shares)
        .flat_map(|(lines, share)| lines.into_iter().take(share))
        .collect()
}

/// A missing and queued item's lines: what is on its way first. `words` say
/// which is which: queued, then missing. Each app has its share of the
/// places, so one with a long list doesn't hide the others.
pub fn missing_lines(
    reads: &[Read],
    options: &Map<String, Value>,
    words: (&str, &str),
) -> Vec<Line> {
    let most = options
        .get("pageSize")
        .and_then(Value::as_str)
        .and_then(|size| size.parse::<usize>().ok())
        .unwrap_or(10)
        .clamp(1, MAX_VIEW_LINES);
    let of = |view: &str, word: &str| -> Vec<Line> {
        let apps: Vec<Vec<Line>> = reads
            .iter()
            .filter(|read| read.view == view)
            .map(|read| {
                read.lines
                    .iter()
                    .flatten()
                    .cloned()
                    .map(|line| with_source(line, &format!("{}, {word}", read.name)))
                    .collect()
            })
            .collect();
        let mut lines = in_turn(apps, most);
        // Newest first where the app says when; the rest keep their order.
        lines.sort_by_key(|line| std::cmp::Reverse(line.at));
        lines
    };
    let mut lines = of("queue", words.0);
    lines.extend(of("missing", words.1));
    lines
}

/// Every connection's lines, one after another, named when there are several.
pub fn all_lines(reads: &[Read], options: &Map<String, Value>) -> Vec<Line> {
    // One app's views are still one app.
    let several = reads.windows(2).any(|pair| pair[0].name != pair[1].name);
    let apps = reads
        .iter()
        .map(|read| {
            read.lines
                .iter()
                .flatten()
                .cloned()
                .map(|line| {
                    if several {
                        with_source(line, &read.name)
                    } else {
                        line
                    }
                })
                .collect()
        })
        .collect();
    in_turn(
        apps,
        number(options, "maximum", MAX_VIEW_LINES, MAX_VIEW_LINES),
    )
}

/// An air quality item's lines: its one place's views, in the order asked
/// (the index first), never mixed round-robin as several apps' are.
/// What a Visitor map shows (GeoMetrikks): each connection's numbers and
/// warnings, then its countries, at most `maximum` of them, busiest first
/// as GeoMetrikks sends them. With several, each line says which one.
pub fn visitor_lines(reads: &[Read], options: &Map<String, Value>) -> Vec<Line> {
    let most = number(options, "maximum", 10, 100);
    let several = reads.len() > 1;
    let mut lines = Vec::new();
    for read in reads {
        let all = read.lines.iter().flatten();
        let (countries, numbers): (Vec<&Line>, Vec<&Line>) =
            all.partition(|line| !line.cells.is_empty());
        for line in numbers.into_iter().chain(countries.into_iter().take(most)) {
            lines.push(if several {
                with_source(line.clone(), &read.name)
            } else {
                line.clone()
            });
        }
    }
    lines.truncate(MAX_VIEW_LINES);
    lines
}

pub fn airquality_lines(reads: &[Read]) -> Vec<Line> {
    reads
        .iter()
        .flat_map(|read| read.lines.iter().flatten().cloned())
        .take(MAX_VIEW_LINES)
        .collect()
}

/// A weather item's lines: its one place's.
pub fn weather_lines(reads: &[Read]) -> Vec<Line> {
    reads
        .first()
        .and_then(|read| read.lines.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => Map::new(),
        }
    }

    fn read(name: &str, lines: Vec<Line>) -> Read {
        Read {
            connection: 0,
            address: String::new(),
            name: name.to_string(),
            view: "",
            lines: Some(lines),
            problem: None,
            missing: None,
            fetched_at: None,
        }
    }

    #[test]
    fn feeds_are_merged_newest_first_and_calendars_soonest_first() {
        let feeds = [
            read(
                "A",
                vec![
                    Line::new("old", "", Some(10)),
                    Line::new("undated", "", None),
                ],
            ),
            read("B", vec![Line::new("new", "by me", Some(20))]),
        ];
        let lines = feed_lines(&feeds, &map(json!({})));
        let shown: Vec<(&str, &str)> = lines
            .iter()
            .map(|line| (line.main.as_str(), line.sub.as_str()))
            .collect();
        assert_eq!(shown, [("new", "B: by me"), ("old", "A"), ("undated", "A")]);
        let one = feed_lines(
            &feeds,
            &map(json!({"maximumAmountPosts": 1, "hideFeedTitle": true})),
        );
        assert_eq!(one, [Line::new("new", "by me", Some(20))]);
        // Named after its address: the feed's own title is shown instead.
        let line = Line::new("post", "", Some(1)).named_from(Some(" Example News ".into()));
        let mut imported = read("news.example.org", vec![line]);
        imported.address = "https://news.example.org/feed.xml".to_string();
        let shown = feed_lines(std::slice::from_ref(&imported), &map(json!({})));
        assert_eq!(shown[0].sub, "Example News");
        imported.name = "My news".to_string();
        assert_eq!(feed_lines(&[imported], &map(json!({})))[0].sub, "My news");

        let now = 1_000_000;
        let apps = [
            read(
                "Sonarr",
                vec![
                    Line::new("later", "", Some(now + 90_000)),
                    Line::new("3 queued", "", None),
                    Line::new("past", "", Some(now - 4_000)),
                    Line::new("far", "", Some(now + 15 * 86_400)),
                ],
            ),
            read("Radarr", vec![Line::new("soon", "cinema", Some(now - 60))]),
        ];
        let lines = calendar_lines(&apps, &map(json!({})), now);
        let shown: Vec<(&str, &str)> = lines
            .iter()
            .map(|line| (line.main.as_str(), line.sub.as_str()))
            .collect();
        assert_eq!(shown, [("soon", "Radarr: cinema"), ("later", "Sonarr")]);
        assert!(lines.iter().all(|line| line.look == Look::Day));
        assert_eq!(
            calendar_lines(&apps, &map(json!({"daysAhead": 1})), now).len(),
            1
        );
        assert!(weather_lines(&[]).is_empty());
    }

    #[test]
    fn downloads_and_missing_media_are_put_together() {
        let bar = |name: &str, value, max| {
            Line::new(name, "state", None).looking(Look::Bar { value, max })
        };
        let of = |name: &str, view, lines| Read {
            view,
            ..read(name, lines)
        };
        let apps = [
            of("qB", "downloads", vec![bar("a", 5, 10), bar("done", 9, 9)]),
            of("NZB", "downloads", vec![bar("b", 0, 4)]),
        ];
        let names = |lines: Vec<Line>| -> Vec<String> {
            lines
                .into_iter()
                .map(|line| format!("{} ({})", line.main, line.sub))
                .collect()
        };
        assert_eq!(
            names(download_lines(&apps, &map(json!({})))),
            ["a (qB: state)", "done (qB: state)", "b (NZB: state)"]
        );
        let some = map(json!({"showCompleted": false, "limitPerIntegration": 1}));
        assert_eq!(
            names(download_lines(&apps[..1], &some)),
            ["a (state)"],
            "one app needs no name"
        );
        let shows = [
            of("Shows", "queue", vec![Line::new("coming", "", None)]),
            of(
                "Shows",
                "missing",
                vec![
                    Line::new("old", "", Some(1)),
                    Line::new("new", "S1", Some(9)),
                ],
            ),
        ];
        assert_eq!(
            names(missing_lines(
                &shows,
                &map(json!({})),
                ("queued", "missing")
            )),
            [
                "coming (Shows, queued)",
                "new (Shows, missing: S1)",
                "old (Shows, missing)"
            ]
        );
        assert_eq!(
            views_of("mediamissing", &map(json!({"showQueued": false}))),
            ["missing"]
        );
        assert_eq!(views_of("weather", &map(json!({}))), [""]);
        // Air quality (s65): the index always, then what is switched on.
        assert_eq!(
            views_of("airquality", &map(json!({}))),
            ["aqi", "uv", "pollutants", "pollen"]
        );
        assert_eq!(
            views_of(
                "airquality",
                &map(
                    json!({"aqiStandard": "us", "showUv": false, "showPollutants": false, "showPollen": false})
                )
            ),
            ["us"]
        );
        assert_eq!(
            views_of(
                "airquality",
                &map(json!({"aqiStandard": "european", "showPollen": false}))
            ),
            ["eu", "uv", "pollutants"]
        );
        assert_eq!(all_lines(&shows, &map(json!({"maximum": 2}))).len(), 2);
    }

    /// One app's long list doesn't hide another's, dated or not.
    #[test]
    fn every_app_has_its_share_of_the_places() {
        let of = |name: &str, view: &'static str, count: i64, dated: bool| Read {
            connection: 0,
            address: String::new(),
            name: name.to_string(),
            view,
            lines: Some(
                (0..count)
                    .map(|at| Line::new(&format!("{name}{at}"), "", dated.then_some(at)))
                    .collect(),
            ),
            problem: None,
            missing: None,
            fetched_at: None,
        };
        let counted = |lines: Vec<Line>| {
            ["S", "F"].map(|name| {
                lines
                    .iter()
                    .filter(|line| line.main.starts_with(name))
                    .count()
            })
        };
        let apps = [of("S", "missing", 20, true), of("F", "missing", 7, false)];
        let shown = missing_lines(&apps, &map(json!({})), ("queued", "missing"));
        assert_eq!(counted(shown), [5, 5]);
        let shown = missing_lines(
            &apps,
            &map(json!({"pageSize": "20"})),
            ("queued", "missing"),
        );
        assert_eq!(counted(shown), [13, 7], "what one leaves, another has");
        let queues = [of("S", "queue", 20, false), of("F", "queue", 1, false)];
        let shown = missing_lines(&queues, &map(json!({})), ("queued", "missing"));
        assert_eq!(counted(shown), [9, 1]);
        let playing = [of("S", "", 20, false), of("F", "", 20, false)];
        assert_eq!(
            counted(all_lines(&playing, &map(json!({"maximum": 3})))),
            [2, 1]
        );
    }

    /// An item asks only for views its apps have.
    #[test]
    fn every_app_has_the_views_its_item_asks_for() -> Result<(), Box<dyn std::error::Error>> {
        for definition in widgets::DEFINITIONS {
            let views = views_of(definition.kind, &Map::new());
            for key in definition.integrations {
                let Some(app) = crate::integrations::built_in(key) else {
                    continue;
                };
                for view in views
                    .iter()
                    .filter(|view| !view.is_empty() && !OPTIONAL_VIEWS.contains(view))
                {
                    assert!(
                        app.views.contains_key(*view),
                        "{key} for {}: {view}",
                        definition.kind
                    );
                }
            }
        }
        Ok(())
    }

    /// Download names and who plays what start with admins only.
    #[test]
    fn items_that_show_more_than_their_apps_tiles_start_private()
    -> Result<(), Box<dyn std::error::Error>> {
        let db = database()?;
        db.execute_batch(
            "INSERT INTO app_connections (id, name, kind, address, created_at) VALUES
                 (4, 'qB', 'qbittorrent', 'http://qb.lan', 0),
                 (5, 'Jelly', 'jellyfin', 'http://jf.lan', 0);",
        )?;
        for (kind, id, private) in [
            ("downloads", 4, true),
            ("mediaserver", 5, true),
            ("latest", 5, false),
            ("mediamissing", 2, false),
        ] {
            let definition = widgets::definition(kind).ok_or(kind)?;
            assert_eq!(
                check_new(
                    &db,
                    definition,
                    &map(json!({"connections": [id]})),
                    &[],
                    true
                )?,
                NewChoice::Fine { private },
                "{kind}"
            );
        }
        Ok(())
    }

    /// Each view is kept apart, and goes when no item asks for it.
    #[test]
    fn views_are_kept_apart() -> Result<(), Box<dyn std::error::Error>> {
        let db = database()?;
        let service = Service::from_key("sonarr").ok_or("sonarr")?;
        for (view, what) in [("", "tile"), ("missing", "missing"), ("queue", "queue")] {
            let found = Found {
                numbers: Vec::new(),
                connection: 2,
                view: view.to_string(),
                service: service.clone(),
                address: "http://tv.lan".to_string(),
                result: Ok(vec![Line::new(what, "", None)]),
            };
            super::record(&db, &found, 1)?;
        }
        let options = map(json!({"connections": [2]}));
        let shown: Vec<(&str, String)> = of_item(&db, "mediamissing", &options)?
            .into_iter()
            .map(|read| (read.view, read.lines.unwrap_or_default()[0].main.clone()))
            .collect();
        assert_eq!(
            shown,
            [
                ("queue", "queue".to_string()),
                ("missing", "missing".to_string())
            ]
        );
        db.execute_batch(
            "INSERT INTO dashboards (id, name, position, created_at) VALUES (1, 'Home', 0, 0);
             INSERT INTO tiles (dashboard_id, kind, title, options) VALUES
                 (1, 'mediamissing', 'A', '{\"connections\":[2],\"showQueued\":false}');",
        )?;
        let sealer = WidgetSealer::for_tests();
        let jobs = jobs(&db, &sealer)?;
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].view, "missing");
        let left: Vec<String> = db
            .prepare("SELECT view FROM connection_reads")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(left, ["missing"]);
        Ok(())
    }

    /// Streams asks a server for its own lines, and for its library counts
    /// only when the app has them.
    #[test]
    fn streams_asks_each_app_for_what_it_has() -> Result<(), Box<dyn std::error::Error>> {
        let db = database()?;
        db.execute_batch(
            "INSERT INTO app_connections (id, name, kind, address, created_at) VALUES
                 (5, 'Jelly', 'jellyfin', 'http://jf.lan', 0),
                 (6, 'Plex', 'plex', 'http://plex.lan', 0);
             INSERT INTO dashboards (id, name, position, created_at) VALUES (1, 'Home', 0, 0);
             INSERT INTO tiles (dashboard_id, kind, title, options) VALUES
                 (1, 'mediaserver', 'A', '{\"connections\":[5,6],\"showLibrary\":true}');",
        )?;
        let sealer = WidgetSealer::for_tests();
        let mut asked: Vec<(i64, String)> = jobs(&db, &sealer)?
            .into_iter()
            .map(|job| (job.connection, job.view))
            .collect();
        asked.sort();
        assert_eq!(
            asked,
            [
                (5, String::new()),
                (5, "library".to_string()),
                (6, String::new())
            ]
        );
        Ok(())
    }

    fn database() -> Result<Connection, Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        crate::db::migrate(&mut db)?;
        db.execute_batch(
            "PRAGMA foreign_keys = ON;
             INSERT INTO app_connections (id, name, kind, address, created_at) VALUES
                 (1, 'News', 'rss', 'http://news.lan/feed', 0),
                 (2, 'Shows', 'sonarr', 'http://tv.lan', 0),
                 (3, 'Diary', 'nextcloud-calendar', 'http://cloud.lan', 0);",
        )?;
        Ok(db)
    }

    #[test]
    fn only_the_kinds_own_apps_can_be_chosen_and_only_with_two_factor()
    -> Result<(), Box<dyn std::error::Error>> {
        let db = database()?;
        let rss = widgets::definition("rss").ok_or("rss")?;
        let calendar = widgets::definition("calendar").ok_or("calendar")?;
        let ids = |ids: &[i64]| map(json!({"connections": ids}));
        let fine = |private| NewChoice::Fine { private };
        assert_eq!(check_new(&db, rss, &ids(&[1]), &[], true)?, fine(false));
        assert!(matches!(
            check_new(&db, rss, &ids(&[1]), &[], false)?,
            NewChoice::Refused(OptionRefused::NeedsTwoStep { .. })
        ));
        // Kept as it was: no two-factor needed, even for one since removed.
        assert_eq!(
            check_new(&db, rss, &ids(&[1, 9]), &[1, 9], false)?,
            fine(false)
        );
        for wrong in [2, 9] {
            assert!(matches!(
                check_new(&db, rss, &ids(&[wrong]), &[], true)?,
                NewChoice::Refused(OptionRefused::NotThatApp { .. })
            ));
        }
        assert_eq!(
            check_new(&db, calendar, &ids(&[2]), &[], true)?,
            fine(false)
        );
        assert_eq!(
            check_new(&db, calendar, &ids(&[2, 3]), &[2], true)?,
            fine(true)
        );
        // App news shows any connected app, a plugin's too (#597), which
        // starts admins-only.
        db.execute(
            "INSERT INTO app_connections (id, name, kind, address, created_at)
             VALUES (4, 'Puzzles', 'a-plugins-app', 'http://puzzles.lan', 0)",
            [],
        )?;
        let news = widgets::definition("appnews").ok_or("appnews")?;
        assert_eq!(check_new(&db, news, &ids(&[1]), &[], true)?, fine(false));
        assert_eq!(check_new(&db, news, &ids(&[4]), &[], true)?, fine(true));
        assert!(matches!(
            check_new(&db, rss, &ids(&[4]), &[], true)?,
            NewChoice::Refused(OptionRefused::NotThatApp { .. })
        ));
        assert_eq!(choices(&db, "appnews")?.len(), 4);
        assert_eq!(of_item(&db, "appnews", &ids(&[4]))?.len(), 1);
        assert_eq!(choices(&db, "rss")?, [(1, "News".to_string())]);
        assert_eq!(choices(&db, "calendar")?.len(), 2);
        db.execute_batch(
            "INSERT INTO dashboards (id, name, position, created_at) VALUES (1, 'Home', 0, 0);
             INSERT INTO tiles (dashboard_id, kind, title, options) VALUES
                 (1, 'calendar', 'A', '{\"connections\":[2,3]}'), (1, 'calendar', 'B', '{\"connections\":[2]}'),
                 (1, 'calendar', 'C', '{}'), (1, 'note', 'D', '{\"connections\":2}');",
        )?;
        assert_eq!((uses(&db, 1)?, uses(&db, 2)?, uses(&db, 3)?), (0, 2, 1));
        Ok(())
    }

    #[test]
    fn an_answer_is_shown_only_while_the_connection_is_the_same_place()
    -> Result<(), Box<dyn std::error::Error>> {
        let db = database()?;
        let options = map(json!({"connections": [1, 2, 9]}));
        let service = Service::from_key("rss").ok_or("rss")?;
        let here = "http://news.lan/feed";
        let record = |db: &Connection, address: &str, result: &Result<Vec<Line>, Problem>, now| {
            let found = Found {
                numbers: Vec::new(),
                connection: 1,
                view: String::new(),
                service: service.clone(),
                address: address.to_string(),
                result: result.clone(),
            };
            super::record(db, &found, now)
        };
        let lines = vec![Line::new("Hello", "", Some(5))];
        assert_eq!(of_item(&db, "rss", &options)?[0].lines, None);
        record(&db, here, &Ok(lines.clone()), 10)?;
        let found = of_item(&db, "rss", &options)?;
        assert_eq!(found.len(), 1, "not the sonarr, nor the missing one");
        assert_eq!(found[0].lines, Some(lines.clone()));
        // A failure keeps the lines; a switched-off integration doesn't.
        record(&db, here, &Err(Problem::Refused), 20)?;
        let found = of_item(&db, "rss", &options)?;
        assert_eq!(found[0].lines, Some(lines.clone()));
        assert_eq!(found[0].problem, Some(Problem::Refused));
        record(&db, here, &Err(Problem::Unavailable), 30)?;
        assert_eq!(of_item(&db, "rss", &options)?[0].lines, None);

        // Pointed elsewhere: the old answer isn't shown, a late one isn't
        // kept, and a failure there doesn't bring the old one back.
        record(&db, here, &Ok(lines.clone()), 40)?;
        db.execute(
            "UPDATE app_connections SET address = 'http://other.lan' WHERE id = 1",
            [],
        )?;
        assert_eq!(of_item(&db, "rss", &options)?[0].lines, None);
        record(&db, here, &Ok(lines), 50)?;
        assert_eq!(of_item(&db, "rss", &options)?[0].lines, None);
        record(&db, "http://other.lan", &Err(Problem::Refused), 60)?;
        assert_eq!(of_item(&db, "rss", &options)?[0].lines, None);
        // Removing the connection takes its answer along.
        db.execute("DELETE FROM app_connections WHERE id = 1", [])?;
        let left: i64 = db.query_row("SELECT COUNT(*) FROM connection_reads", [], |row| {
            row.get(0)
        })?;
        assert_eq!(left, 0);
        Ok(())
    }

    #[test]
    fn a_visitor_map_reads_one_window_and_shows_numbers_then_its_countries() {
        assert_eq!(views_of("visitormap", &map(json!({}))), ["visitors_24h"]);
        assert_eq!(
            views_of("visitormap", &map(json!({"window": "week"}))),
            ["visitors_7d"]
        );
        assert_eq!(
            views_of("visitormap", &map(json!({"window": "month"}))),
            ["visitors_30d"]
        );
        assert!(shows_private("visitormap"));
        let country = |name: &str| {
            Line::new(name, "", None).with_cells(vec![crate::widgets::Cell {
                label: "Requests".into(),
                text: "1".into(),
            }])
        };
        let mut lines = vec![Line::new("80", "Requests", None).looking(Look::Number)];
        lines.extend((0..30).map(|n| country(&format!("Country {n}"))));
        let shown = visitor_lines(&[read("Geo", lines)], &map(json!({"maximum": 5})));
        assert_eq!(shown.len(), 6);
        assert_eq!(shown[0].main, "80");
        assert_eq!(shown[5].main, "Country 4");
    }
}
