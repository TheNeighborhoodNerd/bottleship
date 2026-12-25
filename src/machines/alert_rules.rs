//! Container alert rules (C6, from the Dozzle study): kept here, sent to each machine's
//! Ghostship ([`watch_rules_for`]), which applies them and sends back only what matched;
//! each match becomes one [`EventKind::ContainerAlert`] for the places that tick it.
//!
//! Bottleship checks again what Ghostship says: the rule must exist, be on, be of that kind
//! and watch that machine; each rule waits its own time between alerts per container, and each
//! rule sends at most [`PER_HOUR`] an hour. Log words are redacted and cut before
//! they are kept or sent.

use ghostship_proto::alerts::{EventRule, LogRule, MAX_RULES, MetricRule, Pick, WatchRules};
use rusqlite::{Connection, OptionalExtension, params};

pub use matches::PER_HOUR;

/// One rule of any kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    Log(LogRule),
    Metric(MetricRule),
    Event(EventRule),
}

impl Rule {
    pub fn kind(&self) -> &'static str {
        match self {
            Rule::Log(_) => "log",
            Rule::Metric(_) => "metric",
            Rule::Event(_) => "event",
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Rule::Log(rule) => &rule.name,
            Rule::Metric(rule) => &rule.name,
            Rule::Event(rule) => &rule.name,
        }
    }

    pub fn pick(&self) -> &Pick {
        match self {
            Rule::Log(rule) => &rule.pick,
            Rule::Metric(rule) => &rule.pick,
            Rule::Event(rule) => &rule.pick,
        }
    }

    pub fn cooldown_s(&self) -> u32 {
        match self {
            Rule::Log(rule) => rule.cooldown_s,
            Rule::Metric(rule) => rule.cooldown_s,
            Rule::Event(rule) => rule.cooldown_s,
        }
    }

    pub fn check(&self) -> Result<(), String> {
        match self {
            Rule::Log(rule) => rule.check(),
            Rule::Metric(rule) => rule.check(),
            Rule::Event(rule) => rule.check(),
        }
    }

    fn set_id(&mut self, id: u32) {
        match self {
            Rule::Log(rule) => rule.id = id,
            Rule::Metric(rule) => rule.id = id,
            Rule::Event(rule) => rule.id = id,
        }
    }

    pub(crate) fn to_json(&self) -> String {
        match self {
            Rule::Log(rule) => serde_json::to_string(rule),
            Rule::Metric(rule) => serde_json::to_string(rule),
            Rule::Event(rule) => serde_json::to_string(rule),
        }
        .unwrap_or_default()
    }

    pub(crate) fn from_row(kind: &str, json: &str) -> Option<Rule> {
        match kind {
            "log" => serde_json::from_str(json).ok().map(Rule::Log),
            "metric" => serde_json::from_str(json).ok().map(Rule::Metric),
            "event" => serde_json::from_str(json).ok().map(Rule::Event),
            _ => None,
        }
    }

    /// Whether it watches containers on this machine.
    fn on_machine(&self, machine: &str) -> bool {
        self.pick()
            .machine
            .as_deref()
            .is_none_or(|wanted| wanted == machine)
    }
}

/// A kept rule, as the page lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub id: i64,
    pub enabled: bool,
    pub rule: Rule,
    pub made_by: Option<i64>,
    pub made_at: i64,
    /// How many alerts it sent, in how many containers, and the last one.
    pub fired: i64,
    pub containers: i64,
    pub last: Option<(i64, String)>,
    /// Its alerts for this hour are used up: matches are dropped until then.
    pub held_until: Option<i64>,
}

pub fn list(db: &Connection) -> rusqlite::Result<Vec<Saved>> {
    let mut ask = db.prepare(
        "SELECT r.id, r.kind, r.rule, r.enabled, r.made_by, r.made_at,
                coalesce(sum(h.count), 0), count(h.container),
                (SELECT last_at FROM container_alert_hits WHERE rule_id = r.id ORDER BY last_at DESC LIMIT 1),
                (SELECT last_detail FROM container_alert_hits WHERE rule_id = r.id ORDER BY last_at DESC LIMIT 1),
                (SELECT hour_start FROM container_alert_hour WHERE rule_id = r.id AND told >= ?1)
         FROM container_alert_rules r LEFT JOIN container_alert_hits h ON h.rule_id = r.id
         GROUP BY r.id ORDER BY r.id",
    )?;
    let rows = ask.query_map([matches::PER_HOUR], |row| {
        let kind: String = row.get(1)?;
        let json: String = row.get(2)?;
        let last_at: Option<i64> = row.get(8)?;
        let last_detail: Option<String> = row.get(9)?;
        // A rule this Bottleship can't read (written by a newer one) isn't listed.
        let Some(rule) = Rule::from_row(&kind, &json) else {
            return Ok(None);
        };
        Ok(Some(Saved {
            id: row.get(0)?,
            enabled: row.get::<_, i64>(3)? == 1,
            rule,
            made_by: row.get(4)?,
            made_at: row.get(5)?,
            fired: row.get(6)?,
            containers: row.get(7)?,
            last: last_at.zip(last_detail),
            held_until: row.get::<_, Option<i64>>(10)?.map(|start| start + 60 * 60),
        }))
    })?;
    let mut found = Vec::new();
    for row in rows {
        found.extend(row?);
    }
    Ok(found)
}

/// Whether the account that made a rule is the Admin (the owner), who is told when a
/// Co-Admin pauses or deletes it.
pub fn made_by_the_admin(db: &Connection, by: i64) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1 AND role = 'admin' AND owner = 1)",
        [by],
        |row| row.get::<_, bool>(0),
    )
}

pub fn get(db: &Connection, id: i64) -> rusqlite::Result<Option<Saved>> {
    Ok(list(db)?.into_iter().find(|saved| saved.id == id))
}

/// Keeps a new rule; `Err` says why not, in words for the page.
pub fn add(
    db: &Connection,
    mut rule: Rule,
    by: Option<i64>,
    now: i64,
) -> rusqlite::Result<Result<i64, String>> {
    if let Err(why) = rule.check() {
        return Ok(Err(why));
    }
    let count: i64 = db.query_row("SELECT count(*) FROM container_alert_rules", [], |row| {
        row.get(0)
    })?;
    if count >= i64::try_from(MAX_RULES).unwrap_or(50) {
        return Ok(Err(format!(
            "There are {MAX_RULES} container alert rules already: delete one first."
        )));
    }
    // Ids are sent to Ghostship as u32: the database's are far below that.
    rule.set_id(0);
    db.execute(
        "INSERT INTO container_alert_rules (kind, rule, made_by, made_at) VALUES (?1, ?2, ?3, ?4)",
        params![rule.kind(), rule.to_json(), by, now],
    )?;
    Ok(Ok(db.last_insert_rowid()))
}

/// Replaces a rule's settings (its kind stays); its counts stay.
pub fn change(db: &Connection, id: i64, mut rule: Rule) -> rusqlite::Result<Result<(), String>> {
    if let Err(why) = rule.check() {
        return Ok(Err(why));
    }
    rule.set_id(0);
    let changed = db.execute(
        "UPDATE container_alert_rules SET rule = ?2 WHERE id = ?1 AND kind = ?3",
        params![id, rule.to_json(), rule.kind()],
    )?;
    Ok(if changed == 1 {
        Ok(())
    } else {
        Err("That rule is gone.".to_owned())
    })
}

pub fn set_enabled(db: &Connection, id: i64, enabled: bool) -> rusqlite::Result<bool> {
    Ok(db.execute(
        "UPDATE container_alert_rules SET enabled = ?2 WHERE id = ?1",
        params![id, i64::from(enabled)],
    )? == 1)
}

/// Deletes a rule; gives who made it (to tell the Admin when a Co-Admin deletes theirs).
pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<Option<Option<i64>>> {
    let made_by: Option<Option<i64>> = db
        .query_row(
            "SELECT made_by FROM container_alert_rules WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    db.execute("DELETE FROM container_alert_rules WHERE id = ?1", [id])?;
    Ok(made_by)
}

/// The rules one machine applies: those on, watching it (or every machine). Its own id is
/// left out of what is sent (Ghostship doesn't know it).
pub fn watch_rules_for(db: &Connection, machine: &str, now: i64) -> rusqlite::Result<WatchRules> {
    let mut rules = WatchRules {
        at: now,
        logs: vec![],
        events: vec![],
        metrics: vec![],
    };
    for saved in list(db)?
        .into_iter()
        .filter(|saved| saved.enabled && saved.rule.on_machine(machine))
    {
        let Ok(id) = u32::try_from(saved.id) else {
            continue;
        };
        let mut rule = saved.rule;
        rule.set_id(id);
        match rule {
            Rule::Log(mut rule) => {
                rule.pick.machine = None;
                rules.logs.push(rule);
            }
            Rule::Metric(mut rule) => {
                rule.pick.machine = None;
                rules.metrics.push(rule);
            }
            Rule::Event(mut rule) => {
                rule.pick.machine = None;
                rules.events.push(rule);
            }
        }
    }
    Ok(rules)
}

/// The running containers a rule watches now, from the lists machines last sent, as
/// "container (machine)". `None` when the rule chooses by label or stack: those are only
/// known on the machine (its Ghostship matches them itself).
pub fn watching_now(rule: &Rule, machines: &[super::Machine]) -> Option<Vec<String>> {
    // A machine's name only helps when there is more than one.
    let named = machines.len() > 1;
    watched(rule, machines).map(|found| {
        found
            .into_iter()
            .map(|(_, machine, container)| {
                if named {
                    format!("{container} ({machine})")
                } else {
                    container
                }
            })
            .collect()
    })
}

/// The running containers a rule watches now: (machine id, machine name, container).
/// `None` for label and stack choices, as [`watching_now`].
pub fn watched(rule: &Rule, machines: &[super::Machine]) -> Option<Vec<(String, String, String)>> {
    let pick = rule.pick();
    if pick.label.is_some() || pick.stack.is_some() {
        return None;
    }
    let mut found = Vec::new();
    for machine in machines {
        for container in machine.containers.iter().filter(|c| c.state == "running") {
            let subject = ghostship_proto::alerts::Subject {
                name: &container.name,
                image: &container.image,
                labels: &[],
                stack: None,
                machine: &machine.id,
            };
            if pick.matches(&subject) {
                found.push((
                    machine.id.clone(),
                    machine.name.clone(),
                    container.name.clone(),
                ));
            }
        }
    }
    Some(found)
}

mod matches;
pub mod preview;
pub use matches::{
    event_detail, log_detail, metric_detail, record_events, record_logs, record_metrics,
};

#[cfg(test)]
#[path = "alert_rules_tests.rs"]
mod tests;
