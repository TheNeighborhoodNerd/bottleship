//! Asking Prometheus or Grafana to draw something (0.0.6): a query in
//! Prometheus's own language, or a panel of a Grafana dashboard, over any
//! stretch of time, and the names there are to pick from. Only reads, with
//! the connection's own address, key and certificate.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::{Body, Integration, Session, ask, sign_in};
use crate::fetch::Answer;
use crate::web::form::encode_value;
use crate::web::pieces::chart::Unit;
use crate::widgets::Problem;
use crate::widgets::apps::Target;

/// The app connections that can be asked.
pub const PROMETHEUS: &str = "prometheus";
pub const GRAFANA: &str = "grafana";
/// The longest query.
pub const MOST_QUERY: usize = 2_000;
/// The most lines drawn; the ones with the highest averages.
pub const MOST_LINES: usize = 12;
/// About how many points a line has.
const POINTS: i64 = 240;
/// The shortest step asked for, in seconds.
const LEAST_STEP: i64 = 15;
/// The most lines asked for (Prometheus 3 and later cut there; an older one
/// sends them all, up to the 1 MB an answer may be).
const MOST_ASKED: usize = 500;
/// The most names and dashboards offered.
const MOST_NAMES: usize = 20_000;
/// The most queries one panel may hold.
const MOST_TARGETS: usize = 26;
/// The longest thing an app said that is shown.
const MOST_SAID: usize = 300;
/// The longest name of a line.
const MOST_LABEL: usize = 120;
/// How a saved query says it is a panel of a Grafana dashboard.
const PANEL: &str = "panel:";

pub fn can_ask(kind: &str) -> bool {
    [PROMETHEUS, GRAFANA].contains(&kind)
}

/// How the numbers of a graph are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Number,
    Percent,
    /// 0 to 1, shown as 0 to 100 %.
    Share,
    Bytes,
    Speed,
    Seconds,
    Millis,
    Celsius,
    Watts,
}

impl Shown {
    pub const ALL: [Self; 9] = [
        Self::Number,
        Self::Percent,
        Self::Share,
        Self::Bytes,
        Self::Speed,
        Self::Seconds,
        Self::Millis,
        Self::Celsius,
        Self::Watts,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Percent => "percent",
            Self::Share => "share",
            Self::Bytes => "bytes",
            Self::Speed => "speed",
            Self::Seconds => "seconds",
            Self::Millis => "millis",
            Self::Celsius => "celsius",
            Self::Watts => "watts",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shown| shown.key() == key)
    }

    pub fn unit(self) -> Unit {
        match self {
            Self::Number => Unit::Number,
            Self::Percent | Self::Share => Unit::Percent,
            Self::Bytes => Unit::Bytes,
            Self::Speed => Unit::Speed,
            Self::Seconds | Self::Millis => Unit::Millis,
            Self::Celsius => Unit::Celsius,
            Self::Watts => Unit::Watts,
        }
    }

    /// What the app's numbers are multiplied by to be in [`Shown::unit`].
    pub fn times(self) -> f64 {
        match self {
            Self::Share => 100.0,
            Self::Seconds => 1_000.0,
            _ => 1.0,
        }
    }

    /// What a Grafana panel's own unit is here.
    fn of_grafana(unit: &str) -> Self {
        match unit {
            "percent" => Self::Percent,
            "percentunit" => Self::Share,
            "bytes" | "decbytes" => Self::Bytes,
            "Bps" | "binBps" => Self::Speed,
            "s" => Self::Seconds,
            "ms" => Self::Millis,
            "celsius" => Self::Celsius,
            "watt" => Self::Watts,
            _ => Self::Number,
        }
    }

    /// What a Prometheus name says it holds, by the usual endings. A
    /// counter is asked for as so many a second.
    fn of_name(name: &str, counter: bool) -> Self {
        let name = name.strip_suffix("_total").unwrap_or(name);
        if name.ends_with("_bytes") {
            if counter { Self::Speed } else { Self::Bytes }
        } else if counter {
            // Seconds a second is a share of the time.
            if name.ends_with("_seconds") {
                Self::Share
            } else {
                Self::Number
            }
        } else if name.ends_with("_timestamp_seconds") {
            Self::Number
        } else if name.ends_with("_seconds") {
            Self::Seconds
        } else if name.ends_with("_celsius") {
            Self::Celsius
        } else if name.ends_with("_ratio") {
            Self::Share
        } else if name.ends_with("_watts") {
            Self::Watts
        } else {
            Self::Number
        }
    }
}

/// One line as the app sent it.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Empty when nothing tells it from the graph itself.
    pub label: String,
    /// (unix seconds, value), oldest first.
    pub points: Vec<(i64, f64)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drawn {
    pub lines: Vec<Line>,
    /// How many lines there were before [`MOST_LINES`].
    pub found: usize,
    /// What a picked panel is called in Grafana.
    pub title: Option<String>,
}

/// Why nothing could be drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    App(Problem),
    /// The app's own words, such as where a query is wrong.
    Said(String),
    /// Grafana has no Prometheus to send a typed query to.
    NoPrometheus,
    /// The dashboard or panel is gone, or it has nothing to ask.
    NoPanel,
}

impl From<Problem> for Trouble {
    fn from(problem: Problem) -> Self {
        Self::App(problem)
    }
}

/// A query as kept: one line, without what can't be typed. `None` when it is
/// empty or too long.
pub fn clean(typed: &str) -> Option<String> {
    let one_line = typed.replace(char::is_control, " ");
    let query = one_line.trim();
    (!query.is_empty() && query.len() <= MOST_QUERY).then(|| query.to_string())
}

/// A dashboard's `uid` and a panel's number, from a kept query.
pub fn panel_of(query: &str) -> Option<(&str, i64)> {
    let (dashboard, panel) = query.strip_prefix(PANEL)?.split_once('/')?;
    Some((uid_ok(dashboard).then_some(dashboard)?, panel.parse().ok()?))
}

fn panel_query(dashboard: &str, panel: i64) -> String {
    [PANEL, dashboard, "/", &panel.to_string()].concat()
}

pub fn uid_ok(uid: &str) -> bool {
    !uid.is_empty()
        && uid.len() <= 100
        && uid
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

/// The seconds between two points of a stretch.
pub fn step(seconds: i64) -> i64 {
    (seconds / POINTS).max(LEAST_STEP)
}

/// One app, signed in to.
struct Asked<'a> {
    kind: &'a str,
    target: &'a Target,
    session: Session,
    key: &'a str,
}

impl<'a> Asked<'a> {
    async fn new(
        integration: &'a Integration,
        target: &'a Target,
        key: Option<&'a str>,
    ) -> Result<Self, Trouble> {
        let key = key.unwrap_or("");
        if integration.needs_key && key.is_empty() {
            return Err(Problem::NoKey.into());
        }
        Ok(Self {
            kind: &integration.key,
            target,
            session: sign_in(integration, target, key).await?,
            key,
        })
    }

    async fn send(&self, path: &str, post: Option<&Value>) -> Result<Value, Trouble> {
        let headers: Vec<(&str, &str)> = self
            .session
            .headers
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let body = post.map(Value::to_string);
        let answer = match &body {
            Some(json) => ask(self.target, "POST", path, &headers, Body::Json(json)).await?,
            None => ask(self.target, "GET", path, &headers, Body::Nothing).await?,
        };
        read(&answer, self.key)
    }

    async fn get(&self, path: &str) -> Result<Value, Trouble> {
        self.send(path, None).await
    }
}

/// An answer's JSON, or why there is none.
fn read(answer: &Answer, key: &str) -> Result<Value, Trouble> {
    let body: Option<Value> = serde_json::from_str(&answer.body).ok();
    match answer.status {
        200..=299 => body.ok_or(Trouble::App(Problem::Unreadable)),
        401 | 403 => Err(Problem::Refused.into()),
        status => match body.as_ref().and_then(|body| said(body, key)) {
            Some(said) => Err(Trouble::Said(said)),
            None => Err(Problem::Status(status).into()),
        },
    }
}

/// What the app says went wrong, never with the key in it.
fn said(body: &Value, key: &str) -> Option<String> {
    let result = body
        .get("results")
        .and_then(Value::as_object)
        .and_then(|results| results.values().find_map(|one| one.get("error")));
    let text = result
        .or_else(|| body.get("error"))
        .or_else(|| body.get("message"))?
        .as_str()?;
    let secret = key.split_once(':').map_or(key, |(_, password)| password);
    if !secret.is_empty() && text.contains(secret) {
        return None;
    }
    let plain: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MOST_SAID)
        .collect();
    let plain = plain.trim();
    (!plain.is_empty()).then(|| plain.to_string())
}

/// Asks for `query` (already [`clean`]) from `from` to `to`.
pub async fn draw(
    integration: &Integration,
    target: &Target,
    key: Option<&str>,
    query: &str,
    from: i64,
    to: i64,
) -> Result<Drawn, Trouble> {
    let asked = Asked::new(integration, target, key).await?;
    let step = step(to - from);
    // On whole steps, so that the same moments are asked for each time.
    let (from, to) = (from - from.rem_euclid(step), to - to.rem_euclid(step));
    if asked.kind == PROMETHEUS {
        let path = [
            "/api/v1/query_range?query=",
            &encode_value(query),
            "&start=",
            &from.to_string(),
            "&end=",
            &to.to_string(),
            "&step=",
            &step.to_string(),
            "&limit=",
            &MOST_ASKED.to_string(),
        ]
        .concat();
        return Ok(prometheus_lines(&asked.get(&path).await?)?);
    }
    let sources = Sources::read(&asked.get("/api/frontend/settings").await?);
    let mut title = None;
    let (queries, hidden) = match panel_of(query) {
        Some((dashboard, panel)) => {
            let found = asked.get(&dashboard_path(dashboard)).await?;
            title = panel_picks(&found, dashboard)
                .into_iter()
                .find(|one| one.query == query)
                .map(|one| one.name);
            panel_queries(&found, panel, &sources).ok_or(Trouble::NoPanel)?
        }
        None => {
            let source = sources.prometheus().ok_or(Trouble::NoPrometheus)?;
            let one = json!({
                "refId": "A",
                "datasource": {"uid": source.uid, "type": source.kind},
                "expr": query,
                "range": true,
                "instant": false,
            });
            (vec![one], Vec::new())
        }
    };
    let queries: Vec<Value> = queries
        .into_iter()
        .map(|mut one| {
            one["intervalMs"] = json!(step * 1_000);
            one["maxDataPoints"] = json!(POINTS);
            one
        })
        .collect();
    let post = json!({
        "from": (from * 1_000).to_string(),
        "to": (to * 1_000).to_string(),
        "queries": queries,
    });
    let answer = asked.send("/api/ds/query", Some(&post)).await?;
    let drawn = grafana_lines(&answer, &hidden)?;
    // Some of a panel's queries may fail beside others that answer.
    match said(&answer, asked.key) {
        Some(said) if drawn.lines.is_empty() => Err(Trouble::Said(said)),
        _ => Ok(Drawn { title, ..drawn }),
    }
}

fn dashboard_path(uid: &str) -> String {
    ["/api/dashboards/uid/", uid].concat()
}

/// A line before it has its name.
struct Raw {
    labels: BTreeMap<String, String>,
    /// The name the query itself gives it.
    named: Option<String>,
    points: Vec<(i64, f64)>,
}

fn texts(labels: Option<&Value>) -> BTreeMap<String, String> {
    labels
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string())))
        .collect()
}

fn prometheus_lines(answer: &Value) -> Result<Drawn, Problem> {
    let found = answer
        .pointer("/data/result")
        .and_then(Value::as_array)
        .ok_or(Problem::Unreadable)?;
    let lines = found
        .iter()
        .map(|one| Raw {
            labels: texts(one.get("metric")),
            named: None,
            points: one
                .get("values")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|pair| {
                    let value: f64 = pair.get(1)?.as_str()?.parse().ok()?;
                    Some((whole(pair.get(0)?.as_f64()?), value))
                })
                .collect(),
        })
        .collect();
    Ok(named(lines))
}

fn grafana_lines(answer: &Value, hidden: &[String]) -> Result<Drawn, Problem> {
    let results = answer
        .get("results")
        .and_then(Value::as_object)
        .ok_or(Problem::Unreadable)?;
    let mut lines = Vec::new();
    for (id, result) in results {
        if hidden.contains(id) {
            continue;
        }
        let frames = result.get("frames").and_then(Value::as_array);
        for frame in frames.into_iter().flatten() {
            lines.extend(frame_lines(frame).unwrap_or_default());
        }
    }
    Ok(named(lines))
}

/// The lines of one of Grafana's frames: every column of numbers, over its
/// column of times.
fn frame_lines(frame: &Value) -> Option<Vec<Raw>> {
    let fields = frame.pointer("/schema/fields")?.as_array()?;
    let columns = frame.pointer("/data/values")?.as_array()?;
    let is = |field: &Value, kind: &str| field.get("type").and_then(Value::as_str) == Some(kind);
    let times = columns
        .get(fields.iter().position(|field| is(field, "time"))?)?
        .as_array()?;
    let mut lines = Vec::new();
    for (field, column) in fields.iter().zip(columns) {
        if !is(field, "number") {
            continue;
        }
        let labels = texts(field.get("labels"));
        let config = field.get("config");
        let text = |key: &str| config?.get(key)?.as_str().filter(|name| !name.is_empty());
        let own = field.get("name").and_then(Value::as_str);
        let named = text("displayName")
            // Without a name of its own a query is called by all its labels.
            .or_else(|| text("displayNameFromDS").filter(|name| !name.contains('{')))
            .or_else(|| own.filter(|name| labels.is_empty() && *name != "Value"));
        lines.push(Raw {
            named: named.map(str::to_string),
            labels,
            points: times
                .iter()
                .zip(column.as_array()?)
                .filter_map(|(at, value)| Some((whole(at.as_f64()? / 1_000.0), value.as_f64()?)))
                .collect(),
        });
    }
    Some(lines)
}

fn whole(seconds: f64) -> i64 {
    #[allow(clippy::cast_possible_truncation)]
    let seconds = seconds as i64;
    seconds
}

/// Names each line by what tells it from the others, and keeps the highest.
fn named(mut raw: Vec<Raw>) -> Drawn {
    for line in &mut raw {
        line.points.retain(|(_, value)| value.is_finite());
        line.points.sort_by_key(|(at, _)| *at);
    }
    raw.retain(|line| !line.points.is_empty());
    let found = raw.len();
    let labelled: Vec<&BTreeMap<String, String>> = raw
        .iter()
        .map(|line| &line.labels)
        .filter(|labels| !labels.is_empty())
        .collect();
    let mut telling: Vec<String> = labelled
        .iter()
        .flat_map(|labels| labels.keys())
        .filter(|key| {
            let first = labelled[0].get(*key);
            labelled.iter().any(|labels| labels.get(*key) != first)
        })
        .cloned()
        .collect();
    telling.sort_unstable();
    telling.dedup();
    let mut lines: Vec<(f64, Line)> = raw
        .into_iter()
        .map(|line| {
            let label = line.named.unwrap_or_else(|| {
                let values: Vec<&str> = telling
                    .iter()
                    .filter_map(|key| line.labels.get(key).map(String::as_str))
                    .collect();
                if values.is_empty() {
                    line.labels.get("instance").cloned().unwrap_or_default()
                } else {
                    values.join(" \u{b7} ")
                }
            });
            let average = average(&line.points);
            let label = label.chars().take(MOST_LABEL).collect();
            let points = line.points;
            (average, Line { label, points })
        })
        .collect();
    if found > MOST_LINES {
        lines.sort_by(|a, b| b.0.total_cmp(&a.0));
        lines.truncate(MOST_LINES);
    }
    lines.sort_by(|a, b| a.1.label.cmp(&b.1.label));
    Drawn {
        lines: lines.into_iter().map(|(_, line)| line).collect(),
        found,
        title: None,
    }
}

pub fn average(points: &[(i64, f64)]) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let count = points.len().max(1) as f64;
    points.iter().map(|(_, value)| value).sum::<f64>() / count
}

/// One of Grafana's data sources.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Source {
    name: String,
    uid: String,
    kind: String,
}

/// Grafana's data sources, as any of its accounts may see them.
struct Sources {
    all: Vec<Source>,
    usual: Option<String>,
}

impl Sources {
    fn read(settings: &Value) -> Self {
        let all = settings
            .get("datasources")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(name, one)| {
                Some(Source {
                    name: name.clone(),
                    uid: one.get("uid")?.as_str()?.to_string(),
                    kind: one.get("type")?.as_str()?.to_string(),
                })
            })
            .collect();
        let usual = settings
            .get("defaultDatasource")
            .and_then(Value::as_str)
            .map(str::to_string);
        Self { all, usual }
    }

    fn find(&self, word: &str) -> Option<&Source> {
        self.all
            .iter()
            .find(|one| one.uid == word)
            .or_else(|| self.all.iter().find(|one| one.name == word))
    }

    fn usual(&self) -> Option<&Source> {
        self.find(self.usual.as_deref()?)
    }

    /// Where a typed query goes: Grafana's default if it is a Prometheus,
    /// else its first one.
    fn prometheus(&self) -> Option<&Source> {
        let is = |one: &&Source| one.kind.contains(PROMETHEUS);
        self.usual().filter(is).or_else(|| self.all.iter().find(is))
    }

    /// The data source a panel or query names, in any way Grafana wrote it.
    fn named(&self, word: Option<&Value>, variables: &Variables) -> Option<Value> {
        let word = match word {
            None | Some(Value::Null) => None,
            Some(Value::String(name)) => Some(name.as_str()),
            Some(one) => one.get("uid").and_then(Value::as_str),
        };
        let one = match word {
            None => self.usual(),
            // What works on other queries' answers has no data source.
            Some("__expr__") => return Some(json!({"uid": "__expr__", "type": "__expr__"})),
            Some(word) => match variables.fill(word).as_str() {
                "default" => self.usual(),
                word => self.find(word),
            },
        }?;
        Some(json!({"uid": one.uid, "type": one.kind}))
    }
}

/// A dashboard's variables with the values it was saved with.
struct Variables(Map<String, Value>);

impl Variables {
    fn of(dashboard: &Value) -> Self {
        let list = dashboard
            .pointer("/templating/list")
            .and_then(Value::as_array);
        let mut found = Map::new();
        for one in list.into_iter().flatten() {
            let Some(name) = one.get("name").and_then(Value::as_str) else {
                continue;
            };
            let value = one.pointer("/current/value").or_else(|| one.get("query"));
            let text = match value {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Array(many)) => {
                    let many: Vec<&str> = many.iter().filter_map(Value::as_str).collect();
                    match many.as_slice() {
                        [one] => (*one).to_string(),
                        _ => ["(", &many.join("|"), ")"].concat(),
                    }
                }
                _ => continue,
            };
            let text = if text.trim_matches(['(', ')']) == "$__all" {
                one.get("allValue")
                    .and_then(Value::as_str)
                    .filter(|all| !all.is_empty())
                    .unwrap_or(".*")
                    .to_string()
            } else {
                text
            };
            found.insert(name.to_string(), Value::String(text));
        }
        Self(found)
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name)?.as_str()
    }

    /// `$name`, `${name}`, `${name:format}` and `[[name]]` with their values.
    /// Grafana's own (`$__interval`) and unknown ones stay as they are.
    fn fill(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find(['$', '[']) {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            match self.first(rest) {
                Some((value, used)) => {
                    out.push_str(value);
                    rest = &rest[used..];
                }
                None => {
                    // Both are one byte long.
                    out.push_str(&rest[..1]);
                    rest = &rest[1..];
                }
            }
        }
        out.push_str(rest);
        out
    }

    /// The value of the variable `text` starts with, and how long that was.
    fn first(&self, text: &str) -> Option<(&str, usize)> {
        let within = |open: &str, close: &str| {
            let inside = text.strip_prefix(open)?;
            let name = &inside[..inside.find(close)?];
            Some((
                name.split([':', '.']).next()?,
                open.len() + name.len() + close.len(),
            ))
        };
        let (name, used) = within("${", "}")
            .or_else(|| within("[[", "]]"))
            .or_else(|| {
                let name = text.strip_prefix('$')?;
                let end = name
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .unwrap_or(name.len());
                Some((&name[..end], end + 1))
            })?;
        Some((self.get(name)?, used))
    }

    fn fill_all(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.fill(text)),
            Value::Array(all) => all.iter().map(|one| self.fill_all(one)).collect(),
            Value::Object(all) => Value::Object(
                all.iter()
                    .map(|(name, one)| (name.clone(), self.fill_all(one)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
}

/// Every panel of a dashboard, those in folded rows too.
fn panels(dashboard: &Value) -> Vec<&Value> {
    let mut found = Vec::new();
    let all = dashboard.get("panels").and_then(Value::as_array);
    for one in all.into_iter().flatten() {
        found.push(one);
        let inside = one.get("panels").and_then(Value::as_array);
        found.extend(inside.into_iter().flatten());
    }
    found
}

/// A panel's queries, ready to send, and the names of those it hides.
fn panel_queries(
    answer: &Value,
    panel: i64,
    sources: &Sources,
) -> Option<(Vec<Value>, Vec<String>)> {
    let dashboard = answer.get("dashboard")?;
    let variables = Variables::of(dashboard);
    let panel = panels(dashboard)
        .into_iter()
        .find(|one| one.get("id").and_then(Value::as_i64) == Some(panel))?;
    let usual = panel.get("datasource");
    let mut hidden = Vec::new();
    let mut queries = Vec::new();
    let targets = panel.get("targets").and_then(Value::as_array)?;
    for one in targets.iter().take(MOST_TARGETS) {
        let id = one.get("refId").and_then(Value::as_str).unwrap_or("A");
        let source = match one.get("datasource") {
            None | Some(Value::Null) => usual,
            own => own,
        };
        let Some(source) = sources.named(source, &variables) else {
            continue;
        };
        if one.get("hide") == Some(&Value::Bool(true)) {
            hidden.push(id.to_string());
        }
        let mut query = variables.fill_all(one);
        query["refId"] = json!(id);
        query["datasource"] = source;
        if query.get("expr").is_some() {
            query["range"] = json!(true);
            query["instant"] = json!(false);
        }
        queries.push(query);
    }
    (!queries.is_empty()).then_some((queries, hidden))
}

/// Something to pick instead of typing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub name: String,
    /// What the app says it is, if it does.
    pub about: String,
    /// What to ask for.
    pub query: String,
    pub shown: Shown,
}

/// A Grafana dashboard, whose panels can be picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub uid: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Picks {
    pub boards: Vec<Board>,
    pub names: Vec<Pick>,
}

/// What there is to draw: a Prometheus's names; a Grafana's dashboards and
/// the names in its Prometheus; or, with `board`, that dashboard's panels.
pub async fn picks(
    integration: &Integration,
    target: &Target,
    key: Option<&str>,
    board: Option<&str>,
) -> Result<Picks, Trouble> {
    let asked = Asked::new(integration, target, key).await?;
    if asked.kind == PROMETHEUS {
        return Ok(Picks {
            boards: Vec::new(),
            names: names(&asked, "").await?,
        });
    }
    if let Some(uid) = board.filter(|uid| uid_ok(uid)) {
        return Ok(Picks {
            boards: Vec::new(),
            names: panel_picks(&asked.get(&dashboard_path(uid)).await?, uid),
        });
    }
    let (boards, settings) = tokio::join!(
        asked.get("/api/search?type=dash-db&limit=1000"),
        asked.get("/api/frontend/settings"),
    );
    let boards = boards?
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|one| {
            let uid = one.get("uid")?.as_str().filter(|uid| uid_ok(uid))?;
            Some(Board {
                uid: uid.to_string(),
                name: one.get("title")?.as_str()?.to_string(),
            })
        })
        .collect();
    let names = match Sources::read(&settings?).prometheus() {
        // The dashboards can still be picked from without the names.
        Some(source) if uid_ok(&source.uid) => {
            let start = ["/api/datasources/uid/", &source.uid, "/resources"].concat();
            names(&asked, &start).await.unwrap_or_default()
        }
        _ => Vec::new(),
    };
    Ok(Picks { boards, names })
}

async fn names(asked: &Asked<'_>, start: &str) -> Result<Vec<Pick>, Trouble> {
    let (all, about) = (
        [start, "/api/v1/label/__name__/values"].concat(),
        [start, "/api/v1/metadata"].concat(),
    );
    let (all, about) = tokio::join!(asked.get(&all), asked.get(&about));
    // Without what they mean, the names still help.
    Ok(name_picks(&all?, &about.unwrap_or_default()))
}

fn name_picks(all: &Value, about: &Value) -> Vec<Pick> {
    let text = |name: &str, what: &str| {
        about
            .get("data")
            .and_then(|data| data.get(name)?.get(0)?.get(what)?.as_str())
            .unwrap_or("")
    };
    let all = all.get("data").and_then(Value::as_array);
    all.into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .take(MOST_NAMES)
        .map(|name| {
            // A histogram's parts are told about under its own name.
            let part = ["_bucket", "_count", "_sum"]
                .iter()
                .find_map(|end| name.strip_suffix(end))
                .filter(|whole| ["histogram", "summary"].contains(&text(whole, "type")));
            let counter =
                part.is_some() || text(name, "type") == "counter" || name.ends_with("_total");
            Pick {
                name: name.to_string(),
                about: text(part.unwrap_or(name), "help").to_string(),
                // A counter only ever climbs: how fast is what it says.
                query: if counter {
                    ["rate(", name, "[5m])"].concat()
                } else {
                    name.to_string()
                },
                shown: Shown::of_name(name, counter),
            }
        })
        .collect()
}

fn panel_picks(answer: &Value, uid: &str) -> Vec<Pick> {
    let Some(dashboard) = answer.get("dashboard") else {
        return Vec::new();
    };
    panels(dashboard)
        .into_iter()
        .filter(|panel| {
            let targets = panel.get("targets").and_then(Value::as_array);
            targets.is_some_and(|targets| !targets.is_empty())
        })
        .filter_map(|panel| {
            let id = panel.get("id")?.as_i64()?;
            let text = |key: &str| panel.get(key).and_then(Value::as_str).unwrap_or("").trim();
            let title = text("title");
            Some(Pick {
                name: if title.is_empty() {
                    ["#", &id.to_string()].concat()
                } else {
                    title.to_string()
                },
                about: text("description").to_string(),
                query: panel_query(uid, id),
                shown: Shown::of_grafana(
                    panel
                        .pointer("/fieldConfig/defaults/unit")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                ),
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "queries_tests.rs"]
mod tests;
