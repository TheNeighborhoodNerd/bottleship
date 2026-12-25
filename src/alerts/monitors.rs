//! Which alert places hear a monitor, and how often one monitor may alert
//! (Uptime Kuma parity, part U3, #336).

use rusqlite::Connection;

/// The most app alerts (down, up, still down) one monitor sends in an hour.
/// The last one says it keeps changing; the rest of the hour is quiet for
/// that monitor only, so a flapping check can't use up a place's alerts and
/// crowd out machine, backup or certificate alerts.
pub const PER_MONITOR_HOUR: i64 = 6;

/// What one monitor may send now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorAllowance {
    Send,
    /// The last one this hour: say it keeps changing.
    Last,
    Quiet,
}

/// Counts one app alert against a monitor's hour.
pub fn take_hour(db: &Connection, address: &str, now: i64) -> rusqlite::Result<MonitorAllowance> {
    let found: Option<(i64, i64)> = rusqlite::OptionalExtension::optional(db.query_row(
        "SELECT alert_hour_start, alert_hour_count FROM monitors WHERE address = ?1",
        [address],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ))?;
    // A monitor that is gone (or an address that never was one) has no
    // count to keep: its alert goes.
    let Some((start, count)) = found else {
        return Ok(MonitorAllowance::Send);
    };
    let (start, count) = if now - start >= 60 * 60 {
        (now, 0)
    } else {
        (start, count)
    };
    if count >= PER_MONITOR_HOUR {
        // Held back: the latest state is sent when the hour is over.
        db.execute(
            "UPDATE monitors SET alert_held = 1 WHERE address = ?1",
            [address],
        )?;
        return Ok(MonitorAllowance::Quiet);
    }
    db.execute(
        "UPDATE monitors SET alert_hour_start = ?1, alert_hour_count = ?2 WHERE address = ?3",
        (start, count + 1, address),
    )?;
    Ok(if count + 1 == PER_MONITOR_HOUR {
        MonitorAllowance::Last
    } else {
        MonitorAllowance::Send
    })
}

/// Said with a monitor's last alert this hour.
pub fn keeps_changing_note() -> String {
    format!(
        "\n\nThis app keeps changing: that is {PER_MONITOR_HOUR} alerts about it this hour, so more are held back. Its latest state is sent when the hour is over."
    )
}

/// The start of a monitor's current alert hour (after [`take_hour`]).
pub fn hour_start(db: &Connection, address: &str) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT alert_hour_start FROM monitors WHERE address = ?1",
        [address],
        |row| row.get(0),
    )
}

/// Gives one alert back to a monitor's hour: nothing was delivered (every
/// place was at its own limit, or every send failed). Only into the hour it
/// was counted in, and never below zero.
pub fn give_back_hour(db: &Connection, address: &str, hour_start: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE monitors SET alert_hour_count = max(alert_hour_count - 1, 0)
          WHERE address = ?1 AND alert_hour_start = ?2",
        (address, hour_start),
    )?;
    Ok(())
}

/// Notes which state an app alert told (a delivered down or still down is
/// down; up is up).
pub fn set_told(db: &Connection, address: &str, up: bool) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE monitors SET told_up = ?1 WHERE address = ?2",
        (i64::from(up), address),
    )?;
    Ok(())
}

/// What a catch-up is owed: after an hour in which alerts were held back, the
/// monitor's current state when it isn't the one last told. Clears the hold
/// either way. `None`: nothing owed (yet).
pub fn catch_up(
    db: &Connection,
    address: &str,
    up_now: Option<bool>,
    now: i64,
) -> rusqlite::Result<Option<bool>> {
    let found: Option<(i64, i64, Option<i64>)> =
        rusqlite::OptionalExtension::optional(db.query_row(
            "SELECT alert_held, alert_hour_start, told_up FROM monitors WHERE address = ?1",
            [address],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ))?;
    let Some((held, start, told)) = found else {
        return Ok(None);
    };
    if held == 0 || now - start < 60 * 60 {
        return Ok(None);
    }
    // Quiet hours would hold it: it stays owed until they end.
    if super::quiet::running(db, now)?.is_some() {
        return Ok(None);
    }
    db.execute(
        "UPDATE monitors SET alert_held = 0 WHERE address = ?1",
        [address],
    )?;
    Ok(up_now.filter(|up| told != Some(i64::from(*up))))
}

/// Clears a hold: an alert about the current state is being sent anyway.
pub fn clear_held(db: &Connection, address: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE monitors SET alert_held = 0 WHERE address = ?1",
        [address],
    )?;
    Ok(())
}

/// Whether only the chosen places hear a monitor (even with none left).
pub fn only_chosen(db: &Connection, address: &str) -> rusqlite::Result<bool> {
    Ok(rusqlite::OptionalExtension::optional(db.query_row(
        "SELECT alerts_only FROM monitors WHERE address = ?1",
        [address],
        |row| row.get::<_, i64>(0),
    ))? == Some(1))
}

/// What the activity log says when a monitor's places are changed.
pub fn log_words(name: &str, chosen: usize) -> String {
    if chosen == 0 {
        format!("{name}: alerts go to every place that takes app alerts")
    } else {
        format!("{name}: alerts go to {chosen} chosen place(s)")
    }
}

/// The places a monitor's alerts go to when [`only_chosen`].
pub fn chosen_places(db: &Connection, address: &str) -> rusqlite::Result<Vec<i64>> {
    db.prepare("SELECT destination_id FROM monitor_alert_places WHERE address = ?1")?
        .query_map([address], |row| row.get(0))?
        .collect()
}

/// Saves a monitor's chosen places (empty: the default, every place that
/// takes app alerts). Places that don't exist are left out; `false` when
/// there is no such monitor or a place doesn't exist.
pub fn set_places(db: &Connection, address: &str, places: &[i64]) -> rusqlite::Result<bool> {
    let monitor: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM monitors WHERE address = ?1)",
        [address],
        |row| row.get(0),
    )?;
    if !monitor {
        return Ok(false);
    }
    for place in places {
        let real: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM alert_destinations WHERE id = ?1)",
            [place],
            |row| row.get(0),
        )?;
        if !real {
            return Ok(false);
        }
    }
    db.execute(
        "DELETE FROM monitor_alert_places WHERE address = ?1",
        [address],
    )?;
    db.execute(
        "UPDATE monitors SET alerts_only = ?1 WHERE address = ?2",
        (i64::from(!places.is_empty()), address),
    )?;
    for place in places {
        db.execute(
            "INSERT OR IGNORE INTO monitor_alert_places (address, destination_id) VALUES (?1, ?2)",
            (address, place),
        )?;
    }
    Ok(true)
}

/// How saving a monitor's places went.
#[derive(Debug, PartialEq, Eq)]
pub enum Saved {
    NoMonitor,
    NoPlace,
    Unchanged,
    /// Changed: the words for the activity log.
    Changed(String),
}

/// Saves a monitor's places and says how it went.
pub fn save(db: &Connection, address: &str, places: &[i64]) -> rusqlite::Result<Saved> {
    let name: Option<String> = rusqlite::OptionalExtension::optional(db.query_row(
        "SELECT name FROM monitors WHERE address = ?1",
        [address],
        |row| row.get(0),
    ))?;
    let Some(name) = name else {
        return Ok(Saved::NoMonitor);
    };
    let mut before = chosen_places(db, address)?;
    let was_only = only_chosen(db, address)?;
    if !set_places(db, address, places)? {
        return Ok(Saved::NoPlace);
    }
    let mut after = chosen_places(db, address)?;
    before.sort_unstable();
    after.sort_unstable();
    Ok(if before == after && was_only == !after.is_empty() {
        Saved::Unchanged
    } else {
        Saved::Changed(log_words(&name, after.len()))
    })
}
