//! Status, Graphs (0.0.5): pick a reading and a range, and see it drawn,
//! with no query language (study G1). The readings are the ones Bottleship
//! already keeps for 7 days: every host's processor, memory and load side
//! by side, a check's answer time, and a dashboard's numbers.

use axum::response::Response;
use maud::html;

use crate::auth::AdminSession;
use crate::web::pages::common::{ADMIN_STATUS_GRAPHS, server_error};
use crate::web::pages::monitor::status_tabs;
use crate::web::pieces::chart::{self, Chart, Series, Top, Unit};
use crate::web::pieces::tabs::{Choice, choice};
use crate::web::text::Text;
use crate::web::ui::{Ui, page};
use crate::web::{Context, now};

/// Most points a line gets, whatever the range.
const MOST_POINTS: i64 = 300;

/// The ranges offered: all within the 7 days the readings are kept.
const RANGES: [(&str, i64, Text); 4] = [
    ("1h", 3_600, Text::MonitorRangeHour),
    ("6h", 6 * 3_600, Text::MonitorRange6Hours),
    ("24h", 24 * 3_600, Text::MonitorRangeDay),
    ("7d", 7 * 24 * 3_600, Text::MonitorRangeWeek),
];

/// What can be drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Reading {
    HostCpu,
    HostMemory,
    HostLoad,
    Check(String),
    Number(i64),
}

impl Reading {
    fn parse(word: &str) -> Option<Self> {
        match word {
            "host-cpu" => Some(Reading::HostCpu),
            "host-memory" => Some(Reading::HostMemory),
            "host-load" => Some(Reading::HostLoad),
            _ => {
                if let Some(address) = word.strip_prefix("check:") {
                    Some(Reading::Check(address.to_string()))
                } else {
                    word.strip_prefix("number:")
                        .and_then(|id| id.parse().ok())
                        .map(Reading::Number)
                }
            }
        }
    }

    fn word(&self) -> String {
        match self {
            Reading::HostCpu => "host-cpu".into(),
            Reading::HostMemory => "host-memory".into(),
            Reading::HostLoad => "host-load".into(),
            Reading::Check(address) => format!("check:{address}"),
            Reading::Number(id) => format!("number:{id}"),
        }
    }
}

/// Averages `points` (oldest first) into at most [`MOST_POINTS`] stretches.
fn thin(points: Vec<(i64, f64)>, from: i64, to: i64) -> Vec<(i64, f64)> {
    // Rounded up, so the stretch never makes more than MOST_POINTS buckets.
    let bucket = ((to - from + MOST_POINTS - 1) / MOST_POINTS).max(1);
    let mut out: Vec<(i64, f64)> = Vec::new();
    let mut current: Option<(i64, i64, f64, f64)> = None; // (bucket, at sum, value sum, n)
    for (at, value) in points {
        let key = (at - from) / bucket;
        match &mut current {
            Some((k, ats, sum, n)) if *k == key => {
                *ats += at;
                *sum += value;
                *n += 1.0;
            }
            _ => {
                if let Some((_, ats, sum, n)) = current.take() {
                    out.push((ats / n as i64, sum / n));
                }
                current = Some((key, at, value, 1.0));
            }
        }
    }
    if let Some((_, ats, sum, n)) = current {
        out.push((ats / n as i64, sum / n));
    }
    out
}

/// `GET /admin/monitor/graphs?reading=&range=`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    // What a connected Prometheus or Grafana keeps has its own page.
    if context.query.get("graph").is_some() {
        return super::query_graphs::show(&who, &context).await;
    }
    let at = now();
    let (range_key, range_seconds, _) = context
        .query
        .get("range")
        .and_then(|key| RANGES.iter().find(|(k, _, _)| *k == key))
        .copied()
        .unwrap_or(RANGES[2]);
    let from = at - range_seconds;
    let asked = context.query.get("reading").and_then(Reading::parse);
    let found = context
        .state
        .db
        .read(move |db| {
            let machines = crate::machines::list(db)?;
            let checks: Vec<(String, String)> = crate::uptime::monitors(db, at)?
                .into_iter()
                .map(|monitor| (monitor.address, monitor.name))
                .collect();
            let numbers = crate::history::rules::series_named(db)?;
            // What is drawn when nothing is asked: the hosts' processors,
            // or the first check when there are no hosts.
            let reading = asked.or_else(|| {
                if !machines.is_empty() {
                    Some(Reading::HostCpu)
                } else {
                    checks
                        .first()
                        .map(|(address, _)| Reading::Check(address.clone()))
                }
            });
            let bucket = ((range_seconds + MOST_POINTS - 1) / MOST_POINTS).max(1);
            let mut lines: Vec<(String, Vec<(i64, f64)>)> = Vec::new();
            match &reading {
                Some(host @ (Reading::HostCpu | Reading::HostMemory | Reading::HostLoad)) => {
                    for machine in &machines {
                        let points = crate::machines::basics(db, &machine.id, from, at, bucket)?
                            .iter()
                            .map(|reading| {
                                let value = match host {
                                    Reading::HostCpu => reading.cpu,
                                    Reading::HostMemory if reading.memory_total > 0 => {
                                        reading.memory_used * 100.0 / reading.memory_total as f64
                                    }
                                    Reading::HostMemory => 0.0,
                                    _ => reading.load1,
                                };
                                (reading.at, value)
                            })
                            .collect();
                        lines.push((machine.name.clone(), points));
                    }
                }
                Some(Reading::Check(address)) => {
                    let name = checks
                        .iter()
                        .find(|(a, _)| a == address)
                        .map(|(_, name)| name.clone())
                        .unwrap_or_else(|| address.clone());
                    let points = crate::uptime::response_times(db, address, from, at, MOST_POINTS)?;
                    lines.push((name, points));
                }
                Some(Reading::Number(id)) => {
                    let name = numbers
                        .iter()
                        .find(|(i, _)| i == id)
                        .map(|(_, name)| name.clone())
                        .unwrap_or_default();
                    let points = crate::history::readings(db, *id, from)?;
                    lines.push((name, thin(points, from, at)));
                }
                None => {}
            }
            let saved = crate::dashboards::query_graphs::list(db)?;
            Ok((machines.len(), checks, numbers, reading, lines, saved))
        })
        .await;
    let (hosts, checks, numbers, reading, lines, saved) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let reading_word = reading.as_ref().map(Reading::word).unwrap_or_default();
    let (title, unit, top) = match &reading {
        Some(Reading::HostCpu) => (ui.t(Text::StatusGraphCpu), Unit::Percent, Top::Fixed(100.0)),
        Some(Reading::HostMemory) => (
            ui.t(Text::StatusGraphMemory),
            Unit::Percent,
            Top::Fixed(100.0),
        ),
        Some(Reading::HostLoad) => (ui.t(Text::StatusGraphLoad), Unit::Number, Top::AtLeast(1.0)),
        Some(Reading::Check(_)) => (
            ui.t(Text::MonitorResponseHeading),
            Unit::Millis,
            Top::AtLeast(100.0),
        ),
        Some(Reading::Number(_)) => (
            ui.t(Text::StatusGraphNumber),
            Unit::Number,
            Top::AtLeast(1.0),
        ),
        None => (
            ui.t(Text::StatusGraphNothing),
            Unit::Number,
            Top::AtLeast(1.0),
        ),
    };
    let subtitle = ui.t(Text::StatusGraphSubtitle);
    let range_label = ui.t(Text::MonitorRangeLabel);
    let range_words: Vec<_> = RANGES.iter().map(|(_, _, text)| ui.t(*text)).collect();
    let encoded = crate::web::form::percent_encode(&reading_word);
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::MonitorTitle), crate::web::ui::PageHead::lead(ui.t(Text::StatusGraphsIntro))))
        (status_tabs(&ui, ADMIN_STATUS_GRAPHS, &[]))
        (super::query_graphs::chips(&saved, None))
        (super::query_graphs::notice(&context))
        div.list-bar {
            form.list-search method="get" action=(ADMIN_STATUS_GRAPHS) {
                input type="hidden" name="range" value=(range_key);
                label.visually-hidden for="graph-reading" { (ui.t(Text::StatusGraphPick)) }
                select.text-input #graph-reading name="reading" {
                    @if hosts > 0 {
                        optgroup label=(ui.t(Text::StatusGraphHosts)) {
                            option value="host-cpu" selected[reading_word == "host-cpu"] { (ui.t(Text::StatusGraphCpu)) }
                            option value="host-memory" selected[reading_word == "host-memory"] { (ui.t(Text::StatusGraphMemory)) }
                            option value="host-load" selected[reading_word == "host-load"] { (ui.t(Text::StatusGraphLoad)) }
                        }
                    }
                    @if !checks.is_empty() {
                        optgroup label=(ui.t(Text::StatusGraphChecks)) {
                            @for (address, name) in &checks {
                                @let word = format!("check:{address}");
                                option value=(word) selected[reading_word == word] { (name) (' ') ('\u{2013}') (' ') (address) }
                            }
                        }
                    }
                    @if !numbers.is_empty() {
                        optgroup label=(ui.t(Text::StatusGraphNumbers)) {
                            @for (id, name) in &numbers {
                                @let word = format!("number:{id}");
                                option value=(word) selected[reading_word == word] { (name) }
                            }
                        }
                    }
                }
                button.button.button-secondary type="submit" { (ui.t(Text::StatusGraphShow)) }
            }
            (choice(&range_label, &RANGES.iter().zip(&range_words).map(|((key, _, _), words)| Choice {
                href: [ADMIN_STATUS_GRAPHS, "?reading=", &encoded, "&range=", key].concat(),
                label: words,
                count: None,
                chosen: *key == range_key,
            }).collect::<Vec<_>>()))
        }
        @if reading.is_none() {
            (crate::web::pieces::chips::empty(&ui.t(Text::StatusGraphNothing), &ui.t(Text::StatusGraphNothingHow)))
        } @else {
            (chart::card(&Chart {
                title: &title,
                subtitle: &subtitle,
                unit,
                series: lines.iter().map(|(label, points)| Series { label, points: points.clone() }).collect(),
                from: at - range_seconds,
                to: at,
                top,
                low: false,
            }))
            script src=(crate::web::assets::CHART_SCRIPT_PATH) defer {}
        }
    };
    page(&ui, Text::MonitorTitle, false, main)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn readings_read_back_as_written() {
        for reading in [
            Reading::HostCpu,
            Reading::HostMemory,
            Reading::HostLoad,
            Reading::Check("http://192.0.2.1:8096".into()),
            Reading::Number(7),
        ] {
            assert_eq!(Reading::parse(&reading.word()), Some(reading));
        }
        assert_eq!(Reading::parse("number:x"), None);
        assert_eq!(Reading::parse("anything"), None);
    }

    #[test]
    fn thinning_averages_into_at_most_the_most_points() {
        let points: Vec<(i64, f64)> = (0..10_000).map(|at| (at, (at % 2) as f64)).collect();
        let thinned = thin(points, 0, 10_000);
        assert!(thinned.len() as i64 <= MOST_POINTS + 1);
        assert!(thinned.iter().all(|(_, value)| (*value - 0.5).abs() < 0.1));
        assert!(thin(Vec::new(), 0, 10).is_empty());
    }
}
