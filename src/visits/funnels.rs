//! Counted links and step funnels (job 7, part A). Our own design: each step
//! is a count by day of one thing, never a person. A **counted link**
//! (`/go/<name>`) adds one to its day and sends the visitor on; nothing is
//! added to the address it sends them to. A **funnel** is two to six steps,
//! each a page (its views from the daily totals) or a counted link, shown
//! one after the other with the drop between them. Nothing here keeps an
//! address, a browser, a cookie or a time of day.

use rusqlite::{Connection, OptionalExtension, params};

pub const MAX_LINKS: i64 = 50;
pub const MAX_FUNNELS: i64 = 10;
pub const MIN_STEPS: usize = 2;
pub const MAX_STEPS: usize = 6;
pub const MAX_NAME: usize = 40;
pub const MAX_TARGET: usize = 500;
/// Counts below this are shown as "fewer than 5" on admin pages.
pub const SMALL: i64 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub name: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A page of Bottleship's own, by its address (`/about`).
    Page(String),
    /// A counted link, by its name.
    Link(String),
}

impl Step {
    /// The step as it is written, one to a line.
    pub fn text(&self) -> &str {
        match self {
            Self::Page(path) => path,
            Self::Link(name) => name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Funnel {
    pub id: i64,
    pub name: String,
    pub steps: Vec<Step>,
}

/// Why something wasn't saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    NameBad,
    NameTaken,
    TargetBad,
    TooMany,
    StepsBad,
    NoSuchLink,
}

/// A link's name: lower-case letters, digits and dashes.
pub fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Where a counted link may send people: a web address (`http` or `https`
/// with a host) or a page of this site (one slash, then a path). Never a
/// script, and never `//host`, which a browser reads as another site.
pub fn target_ok(target: &str) -> bool {
    if target.is_empty() || target.len() > MAX_TARGET || target.chars().any(char::is_control) {
        return false;
    }
    if target.contains(' ') {
        return false;
    }
    if let Some(rest) = target.strip_prefix('/') {
        return !rest.starts_with('/') && !rest.starts_with('\\');
    }
    ["https://", "http://"].iter().any(|scheme| {
        target.strip_prefix(scheme).is_some_and(|rest| {
            rest.split('/')
                .next()
                .is_some_and(|host| host.contains('.') || host.starts_with("localhost"))
        })
    })
}

/// Steps typed one to a line: a line starting with a slash is a page, any
/// other is a counted link's name. Two to six, none twice.
pub fn parse_steps(text: &str) -> Result<Vec<Step>, Refused> {
    let mut steps: Vec<Step> = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let step = if line.starts_with('/') {
            if line.len() > 200 || line.chars().any(|c| c.is_control() || c == ' ') {
                return Err(Refused::StepsBad);
            }
            Step::Page(line.to_string())
        } else if name_ok(line) {
            Step::Link(line.to_string())
        } else {
            return Err(Refused::StepsBad);
        };
        if steps.contains(&step) {
            return Err(Refused::StepsBad);
        }
        steps.push(step);
    }
    if (MIN_STEPS..=MAX_STEPS).contains(&steps.len()) {
        Ok(steps)
    } else {
        Err(Refused::StepsBad)
    }
}

fn steps_text(steps: &[Step]) -> String {
    steps.iter().map(Step::text).collect::<Vec<_>>().join("\n")
}

pub fn add_link(
    db: &Connection,
    name: &str,
    target: &str,
    at: i64,
) -> rusqlite::Result<Result<(), Refused>> {
    if !name_ok(name) {
        return Ok(Err(Refused::NameBad));
    }
    if !target_ok(target) {
        return Ok(Err(Refused::TargetBad));
    }
    let count: i64 = db.query_row("SELECT COUNT(*) FROM visit_links", [], |row| row.get(0))?;
    if count >= MAX_LINKS {
        return Ok(Err(Refused::TooMany));
    }
    let made = db.execute(
        "INSERT OR IGNORE INTO visit_links (name, target, made_at) VALUES (?1, ?2, ?3)",
        params![name, target, at],
    )?;
    Ok(if made == 0 {
        Err(Refused::NameTaken)
    } else {
        Ok(())
    })
}

pub fn delete_link(db: &Connection, name: &str) -> rusqlite::Result<()> {
    db.execute("DELETE FROM visit_links WHERE name = ?1", [name])?;
    Ok(())
}

pub fn links(db: &Connection) -> rusqlite::Result<Vec<Link>> {
    db.prepare("SELECT name, target FROM visit_links ORDER BY name")?
        .query_map([], |row| {
            Ok(Link {
                name: row.get(0)?,
                target: row.get(1)?,
            })
        })?
        .collect()
}

/// Where a link goes, without counting (for a robot).
pub fn target_of(db: &Connection, name: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT target FROM visit_links WHERE name = ?1",
        [name],
        |row| row.get(0),
    )
    .optional()
}

/// Counts one use of a link on `day` and returns where it goes, or `None`
/// if there is no such link.
pub fn hit(db: &Connection, name: &str, day: &str) -> rusqlite::Result<Option<String>> {
    let target: Option<String> = db
        .query_row(
            "SELECT target FROM visit_links WHERE name = ?1",
            [name],
            |row| row.get(0),
        )
        .optional()?;
    if target.is_some() {
        db.execute(
            "INSERT INTO visit_link_days (day, name, hits) VALUES (?1, ?2, 1)
             ON CONFLICT (day, name) DO UPDATE SET hits = hits + 1",
            params![day, name],
        )?;
    }
    Ok(target)
}

pub fn add_funnel(
    db: &Connection,
    name: &str,
    steps: &str,
    at: i64,
) -> rusqlite::Result<Result<(), Refused>> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return Ok(Err(Refused::NameBad));
    }
    let steps = match parse_steps(steps) {
        Ok(steps) => steps,
        Err(refused) => return Ok(Err(refused)),
    };
    let known = links(db)?;
    if steps
        .iter()
        .any(|step| matches!(step, Step::Link(name) if !known.iter().any(|l| &l.name == name)))
    {
        return Ok(Err(Refused::NoSuchLink));
    }
    let count: i64 = db.query_row("SELECT COUNT(*) FROM visit_funnels", [], |row| row.get(0))?;
    if count >= MAX_FUNNELS {
        return Ok(Err(Refused::TooMany));
    }
    db.execute(
        "INSERT INTO visit_funnels (name, steps, made_at) VALUES (?1, ?2, ?3)",
        params![name, steps_text(&steps), at],
    )?;
    Ok(Ok(()))
}

pub fn delete_funnel(db: &Connection, id: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM visit_funnels WHERE id = ?1", [id])?;
    Ok(())
}

pub fn funnels(db: &Connection) -> rusqlite::Result<Vec<Funnel>> {
    let rows: Vec<(i64, String, String)> = db
        .prepare("SELECT id, name, steps FROM visit_funnels ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .map(|(id, name, steps)| Funnel {
            id,
            name,
            steps: parse_steps(&steps).unwrap_or_default(),
        })
        .collect())
}

/// How many times a step happened from `first` to `last` (day names).
pub fn count(db: &Connection, step: &Step, first: &str, last: &str) -> rusqlite::Result<i64> {
    match step {
        Step::Page(path) => db.query_row(
            "SELECT COALESCE(SUM(views), 0) FROM visits_daily
             WHERE place = 'bottleship' AND path = ?1 AND day >= ?2 AND day <= ?3",
            params![path, first, last],
            |row| row.get(0),
        ),
        Step::Link(name) => db.query_row(
            "SELECT COALESCE(SUM(hits), 0) FROM visit_link_days
             WHERE name = ?1 AND day >= ?2 AND day <= ?3",
            params![name, first, last],
            |row| row.get(0),
        ),
    }
}

/// One step of a funnel's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counted {
    pub step: Step,
    pub count: i64,
    /// How many fewer than the step before (none for the first, or when it
    /// went up).
    pub dropped: Option<i64>,
}

pub fn counted(
    db: &Connection,
    funnel: &Funnel,
    first: &str,
    last: &str,
) -> rusqlite::Result<Vec<Counted>> {
    let mut out: Vec<Counted> = Vec::new();
    for step in &funnel.steps {
        let count = count(db, step, first, last)?;
        let dropped = out
            .last()
            .map(|before| before.count - count)
            .filter(|drop| *drop > 0);
        out.push(Counted {
            step: step.clone(),
            count,
            dropped,
        });
    }
    Ok(out)
}

#[cfg(test)]
#[path = "funnels_tests.rs"]
mod tests;
