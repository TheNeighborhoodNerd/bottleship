//! The last 24 hours of a dashboard's apps: when each was down (Pro's arc).

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension};

/// How far back the arc reaches.
pub const SPAN: i64 = 24 * 60 * 60;

/// One stretch an app was down, cut to the last 24 hours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outage {
    pub name: String,
    pub from: i64,
    /// When it answered again; `now` while it is still down.
    pub to: i64,
    pub still: bool,
}

/// When these app items (their ids and names) were down in the last 24
/// hours, oldest first. Down means what it means for alerts: as many misses
/// in a row as the check's own timing asks for, so one lost answer is no
/// outage. Two items on one address count once.
pub fn outages(
    db: &Connection,
    tiles: &[(i64, String)],
    now: i64,
) -> rusqlite::Result<Vec<Outage>> {
    let timings = super::timing::all(db)?;
    let mut checked = db.prepare(
        "SELECT at, up FROM uptime_checks WHERE address = ?1 AND at > ?2 AND at <= ?3 ORDER BY at",
    )?;
    let kept = super::kept_addresses(db)?;
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for (tile, name) in tiles {
        let Some(address) = address_of(db, *tile)? else {
            continue;
        };
        let address = super::kept_as(&kept, address);
        if !seen.insert(address.clone()) {
            continue;
        }
        let needed = timings
            .get(&address)
            .map_or(super::MISSES_FOR_DOWN, |own| own.timing.misses_for_down())
            .max(1);
        let rows = checked
            .query_map((&address, now - SPAN, now), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)? == 1))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (from, to) in stretches(&rows, needed) {
            found.push(Outage {
                name: name.clone(),
                from,
                to: to.unwrap_or(now),
                still: to.is_none(),
            });
        }
    }
    found.sort_by_key(|outage| outage.from);
    Ok(found)
}

/// The address asked for this item: its shared app's, or its own.
fn address_of(db: &Connection, tile: i64) -> rusqlite::Result<Option<String>> {
    let row: Option<(String, String)> = db
        .query_row(
            "SELECT COALESCE(a.address, t.address), COALESCE(a.ping_address, '')
               FROM tiles t LEFT JOIN board_apps a ON a.id = t.board_app_id
              WHERE t.id = ?1 AND t.kind = 'app'",
            [tile],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(row.and_then(|(address, ping)| crate::boards::apps::check_address(&address, &ping)))
}

/// Runs of at least `needed` misses: from the first miss to the next answer,
/// `None` where there was none yet.
fn stretches(checks: &[(i64, bool)], needed: i64) -> Vec<(i64, Option<i64>)> {
    let mut found = Vec::new();
    let mut run: Option<(i64, i64)> = None;
    for &(at, up) in checks {
        run = match (run, up) {
            (None, true) => None,
            (None, false) => Some((at, 1)),
            (Some((from, misses)), false) => Some((from, misses + 1)),
            (Some((from, misses)), true) => {
                if misses >= needed {
                    found.push((from, Some(at)));
                }
                None
            }
        };
    }
    if let Some((from, misses)) = run
        && misses >= needed
    {
        found.push((from, None));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_lost_answer_is_no_outage_and_the_last_may_still_go_on() {
        let checks = [
            (10, true),
            (20, false),
            (30, true),
            (40, false),
            (50, false),
            (60, true),
            (70, false),
            (80, false),
        ];
        assert_eq!(stretches(&checks, 2), [(40, Some(60)), (70, None)]);
        assert_eq!(stretches(&checks, 1).len(), 3);
        assert!(stretches(&checks, 3).is_empty());
    }
}
