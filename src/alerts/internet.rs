//! "The internet at home was down" (0.0.6): told once it is back, with how
//! long. Looked at only while a place takes the alert: every minute a
//! connection is opened to one of two public name servers and closed again
//! (every 15 seconds while none answers), with nothing sent over it. What is seen is kept in memory only, so after a
//! restart it starts anew.

use std::net::SocketAddr;
use std::time::Duration;

use jiff::tz::TimeZone;

use crate::db::Db;
use crate::events::EventKind;

const EVERY: Duration = Duration::from_secs(60);
/// While it is out, to know when it came back.
const EVERY_OUT: Duration = Duration::from_secs(15);
const WAIT: Duration = Duration::from_secs(5);
/// Shorter than this is a hiccup.
const LEAST: i64 = 2 * 60;
/// Looks further apart than this were interrupted (the computer slept):
/// nothing is known of the time between.
const GAP: i64 = 5 * 60;

/// Two companies' public name servers, over both kinds of address: any one
/// that answers means the internet is there.
const ASKED: [&str; 4] = [
    "1.1.1.1:443",
    "9.9.9.9:443",
    "[2606:4700:4700::1111]:443",
    "[2620:fe::fe]:443",
];

async fn answers(address: &str) -> bool {
    let Ok(address) = address.parse::<SocketAddr>() else {
        return false;
    };
    matches!(
        tokio::time::timeout(WAIT, tokio::net::TcpStream::connect(address)).await,
        Ok(Ok(_))
    )
}

/// The next ones are only asked when the first doesn't answer.
async fn there() -> bool {
    let [first, second, third, fourth] = ASKED;
    if answers(first).await {
        return true;
    }
    let (second, third, fourth) = tokio::join!(answers(second), answers(third), answers(fourth));
    second || third || fourth
}

/// What was seen so far.
#[derive(Debug, Default)]
struct Watch {
    last: Option<i64>,
    out_since: Option<i64>,
}

impl Watch {
    /// One look. Gives an outage that has just ended: from when to when.
    fn saw(&mut self, up: bool, now: i64) -> Option<(i64, i64)> {
        if self
            .last
            .is_some_and(|last| !(0..=GAP).contains(&(now - last)))
        {
            self.out_since = None;
        }
        self.last = Some(now);
        if up {
            self.out_since
                .take()
                .filter(|from| now - from >= LEAST)
                .map(|from| (from, now))
        } else {
            self.out_since.get_or_insert(now);
            None
        }
    }
}

/// "Home was offline from 02:10 to 02:47, 37 minutes.": the whole message.
fn said(from: i64, to: i64, zone: &TimeZone) -> String {
    let clock = |at| crate::web::clock::time_of_day(at, zone);
    let long = crate::machines::words::how_long(to - from);
    let long = long.strip_suffix(" 0 minutes").unwrap_or(&long);
    if to - from >= 24 * 60 * 60 {
        return format!("Home was offline for {long}, until {}.", clock(to));
    }
    format!(
        "Home was offline from {} to {}, {long}.",
        clock(from),
        clock(to)
    )
}

/// Looks for as long as Bottleship runs.
pub async fn keep_watching(db: Db) {
    let mut watch = Watch::default();
    loop {
        let wanted = db
            .read(|db| super::wanted(db, EventKind::InternetOut))
            .await
            // Not known just now: it goes on as it was, so that one failed
            // read doesn't lose an outage in progress.
            .unwrap_or(watch.last.is_some());
        if !wanted {
            watch = Watch::default();
            tokio::time::sleep(EVERY).await;
            continue;
        }
        let up = there().await;
        if let Some((from, to)) = watch.saw(up, crate::web::now()) {
            let told = db
                .call(move |db| {
                    let zone = crate::uptime::maintenance::site_zone(db)?;
                    crate::events::record(db, EventKind::InternetOut, &said(from, to, &zone), to)
                })
                .await;
            if let Err(error) = told {
                eprintln!("Bottleship could not tell that the internet was down: {error}");
            }
        }
        tokio::time::sleep(if watch.out_since.is_some() {
            EVERY_OUT
        } else {
            EVERY
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn an_outage_is_told_when_it_is_over() {
        let mut watch = Watch::default();
        assert_eq!(watch.saw(true, 0), None);
        for now in (60..600).step_by(15) {
            assert_eq!(watch.saw(false, now), None);
        }
        assert_eq!(watch.saw(true, 600), Some((60, 600)));
        assert_eq!(watch.saw(true, 660), None);
    }

    #[test]
    fn a_hiccup_and_a_sleeping_computer_are_no_outage() {
        let mut watch = Watch::default();
        watch.saw(false, 0);
        assert_eq!(watch.saw(true, 60), None);
        watch.saw(false, 120);
        // Asleep for hours: how long it was out isn't known.
        assert_eq!(watch.saw(true, 20_000), None);
    }

    #[test]
    fn it_says_from_when_to_when() {
        let at = |hour: i64, minute: i64| 1_794_355_200 + hour * 3600 + minute * 60;
        assert_eq!(
            said(at(2, 10), at(2, 47), &TimeZone::UTC),
            "Home was offline from 02:10 to 02:47, 37 minutes."
        );
        assert_eq!(
            said(at(2, 0), at(3, 0), &TimeZone::UTC),
            "Home was offline from 02:00 to 03:00, 1 hour."
        );
        assert_eq!(
            said(at(2, 0), at(53, 5), &TimeZone::UTC),
            "Home was offline for 2 days 3 hours, until 05:05."
        );
    }

    #[test]
    fn every_address_asked_can_be_read() {
        for address in ASKED {
            address.parse::<SocketAddr>().unwrap();
        }
    }
}
