//! The graphs an admin saved on the Graphs page (0.0.6): what to ask a
//! Prometheus or Grafana connection and how to draw it. One that is on a
//! dashboard is asked again on the widgets' timer, for each stretch the
//! Graph item offers, and the item draws the last answer.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value};

use super::graph::{self, GraphLine, GraphReading, SPANS, finely};
use crate::auth::WidgetSealer;
use crate::integrations::queries::{self, Drawn, Shown};
use crate::integrations::{Integration, registry};
use crate::machines::range::Range;
use crate::widgets::apps::Target;

/// The stretches the Graphs page offers.
pub const RANGES: [Range; 6] = [
    Range::Hour,
    Range::SixHours,
    Range::HalfDay,
    Range::Day,
    Range::Week,
    Range::Month,
];
/// The most graphs saved, and the longest name of one.
pub const MOST: i64 = 100;
pub const MOST_NAME: usize = 60;
/// An answer is asked for again after this long, or after one step of its
/// stretch when that is longer.
const LEAST_WAIT: i64 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryGraph {
    pub id: i64,
    pub name: String,
    pub connection: i64,
    pub query: String,
    pub span: Range,
    pub shown: Shown,
}

type Row = (i64, String, i64, String, String, String);

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
    ))
}

fn of_row((id, name, connection, query, span, shown): Row) -> QueryGraph {
    QueryGraph {
        id,
        name,
        connection,
        query,
        span: range(&span),
        shown: Shown::from_key(&shown).unwrap_or(Shown::Number),
    }
}

/// One of [`RANGES`]; a day when it isn't one.
pub fn range(key: &str) -> Range {
    RANGES
        .into_iter()
        .find(|range| range.key() == key)
        .unwrap_or(Range::Day)
}

/// Every saved graph, by name.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<QueryGraph>> {
    let rows: Vec<Row> = db
        .prepare(
            "SELECT id, name, connection_id, query, span, shown FROM query_graphs
             ORDER BY name COLLATE NOCASE, id",
        )?
        .query_map([], row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows.into_iter().map(of_row).collect())
}

pub fn get(db: &Connection, id: i64) -> rusqlite::Result<Option<QueryGraph>> {
    Ok(db
        .query_row(
            "SELECT id, name, connection_id, query, span, shown FROM query_graphs WHERE id = ?1",
            [id],
            row,
        )
        .optional()?
        .map(of_row))
}

/// A graph that was saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Saved {
    pub id: i64,
    /// How many items on dashboards were set back to admins only, because
    /// the graph now shows something else than was opened up to others.
    pub narrowed: usize,
}

/// Saves a new graph (`id` 0) or changes one. `None` when it is refused: no
/// name, no query, no such connection, or too many. Runs in the caller's
/// transaction, so that no one sees the new question's answer on an item
/// that was opened up for the old one.
pub fn save(db: &Connection, graph: &QueryGraph, now: i64) -> rusqlite::Result<Option<Saved>> {
    let name = graph.name.trim();
    let named = !name.is_empty()
        && name.chars().count() <= MOST_NAME
        && !name.chars().any(char::is_control);
    let kind: Option<String> = db
        .query_row(
            "SELECT kind FROM app_connections WHERE id = ?1",
            [graph.connection],
            |row| row.get(0),
        )
        .optional()?;
    let Some(query) = queries::clean(&graph.query) else {
        return Ok(None);
    };
    if !named || !kind.is_some_and(|kind| queries::can_ask(&kind)) {
        return Ok(None);
    }
    let (span, shown) = (graph.span.key(), graph.shown.key());
    if graph.id != 0 {
        let Some(before) = get(db, graph.id)? else {
            return Ok(None);
        };
        db.execute(
            "UPDATE query_graphs SET name = ?1, connection_id = ?2, query = ?3, span = ?4,
                 shown = ?5 WHERE id = ?6",
            params![name, graph.connection, query, span, shown, graph.id],
        )?;
        let mut narrowed = 0;
        if before.connection != graph.connection || before.query != query {
            // The old question's answers aren't the new one's, and who may
            // see them was decided for the old one.
            db.execute(
                "DELETE FROM query_graph_lines WHERE graph_id = ?1",
                [graph.id],
            )?;
            narrowed = narrow_items(db, graph.id)?;
        }
        return Ok(Some(Saved {
            id: graph.id,
            narrowed,
        }));
    }
    let made = db.execute(
        "INSERT INTO query_graphs (name, connection_id, query, span, shown, made_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6 WHERE (SELECT COUNT(*) FROM query_graphs) < ?7",
        params![name, graph.connection, query, span, shown, now, MOST],
    )?;
    Ok((made == 1).then(|| Saved {
        id: db.last_insert_rowid(),
        narrowed: 0,
    }))
}

/// Graph items and the saved graphs each shows, on every site's dashboards.
fn items(db: &Connection) -> rusqlite::Result<Vec<(i64, Vec<i64>)>> {
    let rows: Vec<(i64, String)> = db
        .prepare("SELECT id, options FROM tiles WHERE kind = 'graph'")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, options)| {
            let options: Map<String, Value> = serde_json::from_str(&options).ok()?;
            Some((id, graph::saved(&options)))
        })
        .collect())
}

/// Sets every item showing this graph to admins only. How many weren't.
fn narrow_items(db: &Connection, graph: i64) -> rusqlite::Result<usize> {
    let mut narrowed = 0;
    for (id, _) in items(db)?.iter().filter(|(_, all)| all.contains(&graph)) {
        let (word, min_rank): (String, String) = db.query_row(
            "SELECT visibility, min_rank FROM tiles WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if !super::admins_only(&super::store::tile_access(db, *id, &word, &min_rank)?) {
            super::store::write_tile_access(
                db,
                super::TileId::new(*id),
                &super::TileAccess::Narrower(crate::access::Access::Admins),
            )?;
            narrowed += 1;
        }
    }
    Ok(narrowed)
}

/// Removes one, giving its name. Items on dashboards leave it out.
pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "DELETE FROM query_graphs WHERE id = ?1 RETURNING name",
        [id],
        |row| row.get(0),
    )
    .optional()
}

/// Whether `options` choose a saved graph that `before` didn't.
pub fn newly_chosen(options: &Map<String, Value>, before: &Map<String, Value>) -> bool {
    let before = graph::saved(before);
    graph::saved(options).iter().any(|id| !before.contains(id))
}

/// One question to ask for a dashboard.
pub struct Job {
    pub graph: i64,
    pub connection: i64,
    pub query: String,
    pub span: Range,
    pub address: String,
    pub target: Target,
    pub secret: Option<String>,
    pub integration: Integration,
}

/// What to ask now: each stretch of every graph on a dashboard whose answer
/// has aged. The answers of graphs on none are forgotten.
pub fn jobs(db: &Connection, sealer: &WidgetSealer, now: i64) -> rusqlite::Result<Vec<Job>> {
    let mut wanted: Vec<i64> = items(db)?.into_iter().flat_map(|(_, all)| all).collect();
    wanted.sort_unstable();
    wanted.dedup();
    let answered: Vec<i64> = db
        .prepare("SELECT DISTINCT graph_id FROM query_graph_lines")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in answered.into_iter().filter(|id| !wanted.contains(id)) {
        db.execute("DELETE FROM query_graph_lines WHERE graph_id = ?1", [id])?;
    }
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let available = registry::available(db)?;
    let mut jobs = Vec::new();
    for id in wanted {
        let Some(graph) = get(db, id)? else {
            continue;
        };
        let (kind, address): (String, String) = db.query_row(
            "SELECT kind, address FROM app_connections WHERE id = ?1",
            [graph.connection],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let Some(found) = available
            .iter()
            .find(|item| item.on && item.integration.key == kind && queries::can_ask(&kind))
        else {
            continue;
        };
        for span in SPANS {
            let asked_at: Option<i64> = db
                .query_row(
                    "SELECT asked_at FROM query_graph_lines
                      WHERE graph_id = ?1 AND span = ?2 AND address = ?3",
                    (id, span.key(), &address),
                    |row| row.get(0),
                )
                .optional()?;
            let wait = queries::step(span.seconds()).max(LEAST_WAIT);
            // Asked "in the future": the clock stepped back.
            if asked_at.is_some_and(|at| at <= now && now - at < wait) {
                continue;
            }
            // A key that won't open needs typing again: nothing is asked.
            let Some((target, Ok(secret))) =
                crate::connections::target(db, sealer, graph.connection)?
            else {
                continue;
            };
            jobs.push(Job {
                graph: id,
                connection: graph.connection,
                query: graph.query.clone(),
                span,
                address: address.clone(),
                target,
                secret,
                integration: found.integration.clone(),
            });
        }
    }
    Ok(jobs)
}

/// What came of a [`Job`].
pub struct Answered {
    pub graph: i64,
    pub connection: i64,
    pub query: String,
    pub span: Range,
    pub address: String,
    /// `None`: it failed.
    pub drawn: Option<Drawn>,
}

/// Keeps an answer, unless the graph asks something else by now. One that
/// failed leaves the last answer, and is asked again after its usual wait.
pub fn record(db: &Connection, answered: &Answered, now: i64) -> rusqlite::Result<()> {
    let lines: Option<String> = answered.drawn.as_ref().map(|drawn| {
        let lines = drawn.lines.iter();
        lines
            .map(|line| serde_json::json!([line.label, line.points]))
            .collect::<Value>()
            .to_string()
    });
    db.execute(
        "INSERT INTO query_graph_lines (graph_id, span, address, asked_at, lines)
         SELECT g.id, ?2, ?3, ?4, COALESCE(?5, '[]') FROM query_graphs g
          WHERE g.id = ?1 AND g.query = ?6 AND g.connection_id = ?7
         ON CONFLICT (graph_id, span) DO UPDATE SET
             lines = CASE WHEN ?5 IS NULL AND address = excluded.address
                          THEN lines ELSE excluded.lines END,
             address = excluded.address, asked_at = excluded.asked_at",
        params![
            answered.graph,
            answered.span.key(),
            answered.address,
            now,
            lines,
            answered.query,
            answered.connection
        ],
    )?;
    Ok(())
}

/// A saved graph as a Graph item draws it. `None` when it is gone.
pub fn reading(db: &Connection, id: i64) -> rusqlite::Result<Option<GraphReading>> {
    let Some(graph) = get(db, id)? else {
        return Ok(None);
    };
    let source: String = db.query_row(
        "SELECT name FROM app_connections WHERE id = ?1",
        [graph.connection],
        |row| row.get(0),
    )?;
    let mut lines: Vec<GraphLine> = Vec::new();
    for (at, span) in SPANS.into_iter().enumerate() {
        // Only what was read from the app where it is now.
        let kept: Option<String> = db
            .query_row(
                "SELECT l.lines FROM query_graph_lines l
                   JOIN query_graphs g ON g.id = l.graph_id
                   JOIN app_connections c ON c.id = g.connection_id AND c.address = l.address
                  WHERE l.graph_id = ?1 AND l.span = ?2",
                (id, span.key()),
                |row| row.get(0),
            )
            .optional()?;
        let kept: Vec<(String, Vec<(i64, f64)>)> = kept
            .and_then(|kept| serde_json::from_str(&kept).ok())
            .unwrap_or_default();
        for (label, points) in kept {
            let label = if label.is_empty() {
                graph.name.clone()
            } else {
                label
            };
            let place = match lines.iter().position(|line| line.label == label) {
                // Two lines of one answer may have the same name.
                Some(place) if lines[place].points[at].is_empty() => place,
                _ => {
                    lines.push(GraphLine {
                        label,
                        points: Default::default(),
                    });
                    lines.len() - 1
                }
            };
            lines[place].points[at] = points
                .into_iter()
                .map(|(when, value)| (when, finely(value * graph.shown.times())))
                .collect();
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let values = lines
        .iter()
        .flat_map(|line| line.points.iter().flatten())
        .map(|(_, value)| *value as f64 / graph::FINE);
    let unit = graph.shown.unit().for_values(values);
    Ok(Some(GraphReading {
        what: graph.name,
        source,
        unit,
        lines,
        own_scale: true,
    }))
}

#[cfg(test)]
#[path = "query_graphs_tests.rs"]
mod tests;
