//! What a graph item shows (#585): up to four readings the admin chose, from
//! hosts and connected apps, over the last hour, 12 hours and day, read from
//! what Bottleship keeps.

use rusqlite::{Connection, OptionalExtension};
use serde_json::{Map, Value};

use crate::boards::reads::{Found, GRAPH_VIEW};
use crate::machines::range::Range;
use crate::machines::{Pick, Reading, readings_picked, words};
use crate::web::pieces::chart::Unit;

/// The stretches a graph item offers, shortest first.
pub const SPANS: [Range; 3] = [Range::Hour, Range::HalfDay, Range::Day];
/// What a host can be graphed on.
pub const WHAT: [&str; 6] = ["cpu", "memory", "network", "disk", "load", "temperature"];
/// About how many points a line has, whatever the stretch.
const POINTS: i64 = 180;

/// What a [`GraphLine`]'s values are multiplied by.
pub const FINE: f64 = 10_000.0;

/// How long an app's numbers are kept.
const KEPT: i64 = 24 * 60 * 60;
/// How a saved choice says its source is an app connection.
const APP: &str = "app:";
/// How a saved choice says it is a graph saved on the Graphs page.
const SAVED: &str = "query:";

/// One line, in ten-thousandths so that it compares exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphLine {
    pub label: String,
    /// (unix seconds, value × [`FINE`]), oldest first, one list per [`SPANS`].
    pub points: [Vec<(i64, i64)>; 3],
}

/// One chosen reading of one host or app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphReading {
    /// What is read: "CPU", "Download speed".
    pub what: String,
    /// The host or connection it comes from.
    pub source: String,
    pub unit: Unit,
    pub lines: Vec<GraphLine>,
    /// The scale follows the numbers however small they are: what a saved
    /// graph draws isn't known here.
    pub own_scale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Graph {
    pub now: i64,
    pub readings: Vec<GraphReading>,
}

/// A saved choice taken apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice<'a> {
    /// `<host id>:<what>`, one of [`WHAT`].
    Host(&'a str, &'static str),
    /// `app:<connection id>:<number name>`.
    App(i64, &'a str),
    /// `query:<number>`: a graph saved on the Graphs page.
    Saved(i64),
}

pub fn parse(choice: &str) -> Option<Choice<'_>> {
    if let Some(id) = choice.strip_prefix(SAVED) {
        let id = id.parse().ok().filter(|id| *id > 0)?;
        return Some(Choice::Saved(id));
    }
    if let Some(app) = choice.strip_prefix(APP) {
        let (id, name) = app.split_once(':')?;
        let id = id.parse().ok().filter(|id| *id > 0)?;
        let plain = !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_');
        return plain.then_some(Choice::App(id, name));
    }
    let (host, what) = choice.rsplit_once(':')?;
    let what = WHAT.into_iter().find(|known| *known == what)?;
    (!host.is_empty()).then_some(Choice::Host(host, what))
}

/// Whether a saved word chooses a host's reading.
pub fn is_host(choice: &str) -> bool {
    matches!(parse(choice), Some(Choice::Host(..)))
}

/// A choice's saved word for an app's number.
pub fn app_choice(connection: i64, name: &str) -> String {
    [APP, &connection.to_string(), ":", name].concat()
}

/// The saved word for a graph saved on the Graphs page.
pub fn saved_choice(id: i64) -> String {
    [SAVED, &id.to_string()].concat()
}

fn chosen(options: &Map<String, Value>) -> impl Iterator<Item = Choice<'_>> {
    options
        .get("readings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(parse)
}

/// The app connections a graph's readings come from, each once.
pub fn connections(options: &Map<String, Value>) -> Vec<i64> {
    let mut found = Vec::new();
    for choice in chosen(options) {
        if let Choice::App(id, _) = choice
            && !found.contains(&id)
        {
            found.push(id);
        }
    }
    found
}

/// A new item's options: one saved graph, starting at its own stretch when
/// the item has it.
pub fn item_of(id: i64, span: Range) -> Map<String, Value> {
    let range = if SPANS.contains(&span) {
        span
    } else {
        Range::Day
    };
    let mut options = Map::new();
    options.insert("readings".into(), vec![saved_choice(id)].into());
    options.insert("range".into(), words::range_label(range).into());
    options.insert("layout".into(), words::GRAPH_EACH.into());
    options
}

/// The graphs saved on the Graphs page that this item shows.
pub fn saved(options: &Map<String, Value>) -> Vec<i64> {
    chosen(options)
        .filter_map(|choice| match choice {
            Choice::Saved(id) => Some(id),
            _ => None,
        })
        .collect()
}

/// An imported graph names each reading's app by its place in `ids`; this
/// puts the connection's number there.
pub fn number_readings(options: &mut Map<String, Value>, ids: &[i64]) {
    let Some(Value::Array(readings)) = options.get_mut("readings") else {
        return;
    };
    for reading in readings {
        let renumbered = reading.as_str().and_then(|word| {
            let (place, name) = word.strip_prefix(APP)?.split_once(':')?;
            Some(app_choice(*ids.get(place.parse::<usize>().ok()?)?, name))
        });
        if let Some(word) = renumbered {
            *reading = Value::from(word);
        }
    }
}

/// Keeps one value a minute of each number, and none older than a day.
pub fn keep(db: &Connection, found: &Found, now: i64) -> rusqlite::Result<()> {
    if found.view != GRAPH_VIEW {
        return Ok(());
    }
    db.execute("DELETE FROM graph_numbers WHERE at < ?1", [now - KEPT])?;
    let mut insert = db.prepare(
        "INSERT OR IGNORE INTO graph_numbers (connection_id, name, at, kind, address, value)
         SELECT id, ?4, ?5, kind, address, ?6 FROM app_connections
          WHERE id = ?1 AND kind = ?2 AND address = ?3",
    )?;
    for (name, value) in &found.numbers {
        if value.is_finite() {
            insert.execute((
                found.connection,
                found.service.key(),
                &found.address,
                name,
                now - now.rem_euclid(60),
                value,
            ))?;
        }
    }
    Ok(())
}

/// Forgets the numbers of connections no graph shows any more.
pub fn forget_others(db: &Connection, graphed: &[i64]) -> rusqlite::Result<()> {
    let kept: Vec<i64> = db
        .prepare("SELECT DISTINCT connection_id FROM graph_numbers")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in kept.into_iter().filter(|id| !graphed.contains(id)) {
        db.execute("DELETE FROM graph_numbers WHERE connection_id = ?1", [id])?;
    }
    Ok(())
}

/// Every reading that can be chosen: saved word and "source: what".
pub fn choices(db: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    let mut choices = Vec::new();
    for machine in crate::machines::list(db)? {
        for what in WHAT {
            choices.push((
                [machine.id.as_str(), ":", what].concat(),
                [machine.name.as_str(), ": ", words::graph_what(what)].concat(),
            ));
        }
    }
    let available = crate::integrations::registry::available(db)?;
    let connections: Vec<(i64, String, String)> = db
        .prepare("SELECT id, name, kind FROM app_connections ORDER BY name, id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, name, kind) in connections {
        let Some(found) = available
            .iter()
            .find(|item| item.on && item.integration.key == kind)
        else {
            continue;
        };
        if !found.integration.views.contains_key(GRAPH_VIEW) {
            continue;
        }
        for (word, label) in &found.integration.words {
            match word.strip_prefix("graph_") {
                Some(number) if number != "line" => choices.push((
                    app_choice(id, number),
                    [name.as_str(), ": ", label].concat(),
                )),
                _ => {}
            }
        }
    }
    let names: Vec<(i64, String, String)> = db
        .prepare(
            "SELECT g.id, c.name, g.name FROM query_graphs g
               JOIN app_connections c ON c.id = g.connection_id
              ORDER BY c.name, g.name, g.id",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, source, name) in names {
        choices.push((saved_choice(id), [source.as_str(), ": ", &name].concat()));
    }
    Ok(choices)
}

fn unit(what: &str) -> Unit {
    match what {
        "cpu" | "memory" => Unit::Percent,
        "network" | "disk" | "download" | "upload" => Unit::Speed,
        "temperature" => Unit::Celsius,
        "load" => Unit::Number,
        _ => Unit::Count,
    }
}

fn values(what: &str, reading: &Reading) -> [Option<f64>; 2] {
    match what {
        "cpu" => [Some(reading.cpu), None],
        "memory" => [
            (reading.memory_total > 0)
                .then(|| reading.memory_used as f64 / reading.memory_total as f64 * 100.0),
            None,
        ],
        "network" => match reading.network_total() {
            Some((receive, send)) => [Some(receive), Some(send)],
            None => [None, None],
        },
        "disk" => match reading.disk_total() {
            Some((read, write)) => [Some(read), Some(write)],
            None => [None, None],
        },
        "load" => [Some(reading.load1), None],
        // The hottest sensor.
        _ => [
            reading
                .temperatures
                .iter()
                .map(|sensor| f64::from(sensor.celsius))
                .filter(|celsius| celsius.is_finite())
                .reduce(f64::max),
            None,
        ],
    }
}

/// A line's value as it is kept in [`GraphLine`].
pub(super) fn finely(value: f64) -> i64 {
    // Past any real reading, so the cast can't wrap.
    #[allow(clippy::cast_possible_truncation)]
    let finely = (value * FINE).round().clamp(-9e18, 9e18) as i64;
    finely
}

fn host_reading(
    db: &Connection,
    host: &str,
    what: &'static str,
    now: i64,
) -> rusqlite::Result<Option<GraphReading>> {
    let Some(machine) = crate::machines::get(db, host)? else {
        return Ok(None);
    };
    let labels = match what {
        "network" => [words::LINE_IN, words::LINE_OUT],
        "disk" => [words::LINE_READ, words::LINE_WRITE],
        _ => [words::graph_what(what), ""],
    };
    let mut lines = labels.map(|label| GraphLine {
        label: label.to_string(),
        points: Default::default(),
    });
    for (at, span) in SPANS.into_iter().enumerate() {
        let bucket = span.seconds() / POINTS;
        let since = now - span.seconds();
        for reading in readings_picked(db, host, since, now, bucket, Pick::Average)? {
            for (line, value) in lines.iter_mut().zip(values(what, &reading)) {
                if let Some(value) = value.filter(|value| value.is_finite()) {
                    line.points[at].push((reading.at, finely(value)));
                }
            }
        }
    }
    Ok(Some(GraphReading {
        what: words::graph_what(what).to_string(),
        source: machine.name,
        unit: unit(what),
        lines: lines
            .into_iter()
            .filter(|line| !line.label.is_empty())
            .collect(),
        own_scale: false,
    }))
}

fn app_reading(
    db: &Connection,
    connection: i64,
    number: &str,
    now: i64,
) -> rusqlite::Result<Option<GraphReading>> {
    let row: Option<(String, String)> = db
        .query_row(
            "SELECT name, kind FROM app_connections WHERE id = ?1",
            [connection],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((source, kind)) = row else {
        return Ok(None);
    };
    let what = crate::integrations::registry::available(db)?
        .into_iter()
        .find(|item| item.on && item.integration.key == kind)
        .and_then(|item| {
            item.integration
                .words
                .get(&["graph_", number].concat())
                .cloned()
        });
    let Some(what) = what else {
        return Ok(None);
    };
    let mut line = GraphLine {
        label: what.clone(),
        points: Default::default(),
    };
    for (at, span) in SPANS.into_iter().enumerate() {
        let bucket = span.seconds() / POINTS;
        // Only what was read from the app where it is now.
        line.points[at] = db
            .prepare(
                "SELECT MIN(n.at), AVG(n.value) FROM graph_numbers n
                   JOIN app_connections c
                     ON c.id = n.connection_id AND c.kind = n.kind AND c.address = n.address
                  WHERE n.connection_id = ?1 AND n.name = ?2 AND n.at >= ?3
                  GROUP BY n.at / ?4 ORDER BY 1",
            )?
            .query_map(
                (connection, number, now - span.seconds(), bucket.max(1)),
                |row| Ok((row.get(0)?, finely(row.get(1)?))),
            )?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(Some(GraphReading {
        what,
        source,
        unit: unit(number),
        lines: vec![line],
        own_scale: false,
    }))
}

/// The item's chosen readings. A host or app that is gone is left out, and so
/// are hosts unless `hosts`: their readings are for admins only.
pub fn read(
    db: &Connection,
    options: &Map<String, Value>,
    now: i64,
    hosts: bool,
) -> rusqlite::Result<Graph> {
    let mut readings = Vec::new();
    for choice in chosen(options) {
        readings.extend(match choice {
            Choice::Host(host, what) if hosts => host_reading(db, host, what, now)?,
            Choice::Host(..) => None,
            Choice::App(connection, number) => app_reading(db, connection, number, now)?,
            Choice::Saved(id) => super::query_graphs::reading(db, id)?,
        });
    }
    Ok(Graph { now, readings })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_800_000_000;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = ON;
             INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at)
                 VALUES ('machine-01', 'Media box', '', '', '', '', '', 0);
             INSERT INTO app_connections (id, name, kind, address, created_at) VALUES
                 (1, 'Torrents', 'qbittorrent', 'http://qb.lan', 0),
                 (2, 'News', 'rss', 'http://news.lan/feed', 0);",
        )
        .unwrap();
        db
    }

    fn found(address: &str, value: f64) -> Found {
        Found {
            connection: 1,
            view: GRAPH_VIEW.to_string(),
            service: crate::widgets::Service::from_key("qbittorrent").unwrap(),
            address: address.to_string(),
            result: Ok(Vec::new()),
            numbers: vec![("download".to_string(), value)],
        }
    }

    fn kept(db: &Connection) -> i64 {
        db.query_row("SELECT COUNT(*) FROM graph_numbers", [], |row| row.get(0))
            .unwrap()
    }

    fn options(readings: &[&str]) -> Map<String, Value> {
        let Value::Object(options) = json!({ "readings": readings }) else {
            panic!("an object")
        };
        options
    }

    #[test]
    fn a_choice_is_a_hosts_or_an_apps() {
        assert_eq!(
            parse("machine-01:cpu"),
            Some(Choice::Host("machine-01", "cpu"))
        );
        assert_eq!(
            parse(&app_choice(7, "download")),
            Some(Choice::App(7, "download"))
        );
        for wrong in [
            "app:0:download",
            "app:x:download",
            "app:7:",
            "app:7:A b",
            ":cpu",
            "a:b",
        ] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
        assert!(is_host("machine-01:cpu") && !is_host("app:7:download"));
        assert_eq!(
            connections(&options(&[
                "app:7:download",
                "app:7:upload",
                "machine-01:cpu"
            ])),
            [7]
        );
    }

    #[test]
    fn numbers_are_kept_one_a_minute_for_a_day_and_only_while_shown() {
        let db = db();
        keep(&db, &found("http://qb.lan", 100.0), NOW).unwrap();
        keep(&db, &found("http://qb.lan", 900.0), NOW + 1).unwrap();
        assert_eq!(kept(&db), 1, "one a minute");
        keep(&db, &found("http://elsewhere.lan", 5.0), NOW + 120).unwrap();
        assert_eq!(kept(&db), 1, "not from an address it no longer has");
        let choice = options(&["app:1:download"]);
        let shown = read(&db, &choice, NOW + 60, false).unwrap();
        assert_eq!(shown.readings.len(), 1);
        assert_eq!(shown.readings[0].source, "Torrents");
        assert_eq!(shown.readings[0].unit, Unit::Speed);
        assert_eq!(shown.readings[0].lines[0].points[0], [(NOW, 1_000_000)]);
        // Pointed elsewhere: the old app's numbers aren't drawn as the new one's.
        db.execute(
            "UPDATE app_connections SET address = 'http://new.lan' WHERE id = 1",
            [],
        )
        .unwrap();
        let moved = read(&db, &choice, NOW + 60, false).unwrap();
        assert!(moved.readings[0].lines[0].points[0].is_empty());
        // A day later the first one goes; with no graph, all of them do.
        keep(&db, &found("http://new.lan", 7.0), NOW + KEPT + 60).unwrap();
        assert_eq!(kept(&db), 1);
        forget_others(&db, &[1]).unwrap();
        assert_eq!(kept(&db), 1);
        forget_others(&db, &[2]).unwrap();
        assert_eq!(kept(&db), 0);
    }

    #[test]
    fn hosts_are_left_out_for_anyone_but_admins() {
        let db = db();
        let choice = options(&["machine-01:cpu", "app:1:download"]);
        let sources = |hosts| -> Vec<String> {
            let graph = read(&db, &choice, NOW, hosts).unwrap();
            graph.readings.into_iter().map(|one| one.source).collect()
        };
        assert_eq!(sources(true), ["Media box", "Torrents"]);
        assert_eq!(sources(false), ["Torrents"]);
    }

    #[test]
    fn only_apps_with_a_graph_view_are_offered() {
        let offered = choices(&db()).unwrap();
        let names: Vec<&str> = offered.iter().map(|(_, name)| name.as_str()).collect();
        assert!(names.contains(&"Torrents: Download speed"), "{names:?}");
        assert!(names.iter().any(|name| name.starts_with("Media box: ")));
        assert!(!names.iter().any(|name| name.starts_with("News")));
    }
}
