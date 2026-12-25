//! When the certificate of each `https://` check runs out (Status, 0.0.5):
//! read at most once a day per check, after a round of checks, in the
//! background so a slow app never holds up the round. Only the date is kept.

use rusqlite::{Connection, OptionalExtension};

use crate::db::Db;
use crate::fetch::{self, AppAddress};

const DAY: i64 = 24 * 60 * 60;
/// At most this many certificates are read after one round; the rest wait
/// for the next round, a minute later.
const PER_ROUND: usize = 8;

static RUNNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The `https://` checks whose certificate date is missing or a day old.
pub fn due(db: &Connection, now: i64) -> rusqlite::Result<Vec<String>> {
    db.prepare(
        "SELECT m.address FROM monitors m
         LEFT JOIN check_certificates c ON c.address = m.address
         WHERE m.address LIKE 'https://%' AND m.skip = 0
           AND (c.checked_at IS NULL OR c.checked_at <= ?1)
         ORDER BY c.checked_at IS NOT NULL, c.checked_at LIMIT ?2",
    )?
    .query_map((now - DAY, PER_ROUND as i64), |row| row.get(0))?
    .collect()
}

/// Keeps what was read; nothing when it couldn't be. Rows of checks that are
/// gone are taken away at the same time.
pub fn save(db: &Connection, found: &[(String, Option<i64>)], now: i64) -> rusqlite::Result<()> {
    for (address, runs_out) in found {
        db.execute(
            "INSERT INTO check_certificates (address, not_after, checked_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (address) DO UPDATE SET not_after = excluded.not_after,
                 checked_at = excluded.checked_at",
            (address, runs_out, now),
        )?;
    }
    db.execute(
        "DELETE FROM check_certificates WHERE address NOT IN (SELECT address FROM monitors)",
        [],
    )?;
    Ok(())
}

/// When the certificate of `address` runs out, in Unix seconds, if known.
pub fn runs_out(db: &Connection, address: &str) -> rusqlite::Result<Option<i64>> {
    Ok(db
        .query_row(
            "SELECT not_after FROM check_certificates WHERE address = ?1",
            [address],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten())
}

/// Reads the certificates that are due, of the addresses in `asked`, unless
/// an earlier read still runs.
pub async fn refresh(db: Db, now: i64, asked: Vec<String>) {
    let Ok(_running) = RUNNING.try_lock() else {
        return;
    };
    let Ok(mut due) = db.read(move |db| due(db, now)).await else {
        return;
    };
    due.retain(|address| asked.contains(address));
    if due.is_empty() {
        return;
    }
    let mut reads = tokio::task::JoinSet::new();
    for address in due {
        reads.spawn(async move {
            // What follows a `?` is a request's query, not part of the address.
            let asked = address
                .split_once('?')
                .map_or(address.as_str(), |(head, _)| head);
            let runs_out = match AppAddress::parse_connection(asked) {
                Some(app) if app.secure => fetch::certificate_runs_out(&app).await.ok(),
                _ => None,
            };
            (address, runs_out)
        });
    }
    let mut found = Vec::new();
    while let Some(read) = reads.join_next().await {
        if let Ok(read) = read {
            found.push(read);
        }
    }
    if let Err(error) = db.call(move |db| save(db, &found, now)).await {
        eprintln!("Bottleship could not keep the certificate dates: {error}");
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_https_checks_a_day_old_are_due() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        for address in [
            "https://a.example/",
            "http://b.example/",
            "https://c.example/",
        ] {
            db.execute(
                "INSERT INTO monitors (address, name, since, misses, seen_at) VALUES (?1, 'x', 0, 0, 0)",
                [address],
            )
            .unwrap();
        }
        save(&db, &[("https://c.example/".into(), Some(500))], 1000).unwrap();
        assert_eq!(
            due(&db, 1000).unwrap(),
            vec!["https://a.example/".to_string()]
        );
        assert_eq!(due(&db, 1000 + DAY).unwrap().len(), 2);
        assert_eq!(runs_out(&db, "https://c.example/").unwrap(), Some(500));
        db.execute(
            "DELETE FROM monitors WHERE address = 'https://c.example/'",
            [],
        )
        .unwrap();
        save(&db, &[], 1000).unwrap();
        assert_eq!(runs_out(&db, "https://c.example/").unwrap(), None);
    }
}
