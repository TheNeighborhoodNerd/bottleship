//! The pulse: a check's recent results drawn as a heart monitor's line
//! (2026-12-11: "make the uptime monitor look like a heartbeat").
//!
//! Every mark is one real check, from the saved results; nothing loops. This
//! module decides what each result looks like and where the gaps are; the
//! page draws it (`web::pages::pulse`). Named "pulse" because Bottleship
//! already has a check kind called Heartbeat (a job that checks in).
//!
//! Decided by Claude, 2026-12-11, because #521's brief gives the rules but
//! not these numbers:
//! - **A miss is a bump, two in a row are down.** The engine calls a check
//!   down after two misses ([`super::MISSES_FOR_DOWN`]), so the first miss
//!   of a run is a tiny bump ("missed, trying again") and the rest are flat.
//! - **Slow** is at least twice the check's own usual time (its median over
//!   the last day) and at least 200 ms more, and only once there are
//!   [`MIN_ANSWERS`] answers to go by.
//! - **A gap** is a pause between two results longer than three times the
//!   usual spacing and over five minutes: Bottleship was off, or the check
//!   was paused. It is never drawn as up or down.

use std::collections::HashMap;

use rusqlite::Connection;

use super::Beat;

/// The fewest answers in the last day to decide what is usual.
pub const MIN_ANSWERS: usize = 20;
/// How much slower than usual, at least, counts as slow.
pub const SLOW_EXTRA_MS: i64 = 200;
/// A pause shorter than this is never a gap.
pub const MIN_GAP_SECONDS: i64 = 300;
const DAY: i64 = 24 * 60 * 60;

/// What one result looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// A heartbeat spike.
    Spike,
    /// A lower, wider spike: answered, but slowly.
    Slow,
    /// One tiny bump: missed, trying again.
    Bump,
    /// A flat line: down.
    Flat,
}

/// One thing on the line, oldest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Beat {
        at: i64,
        mark: Mark,
        ms: Option<i64>,
    },
    /// Nothing was recorded between these two moments.
    Gap { from: i64, to: i64 },
}

/// The middle answer time of `answers`, if there are enough of them.
pub fn usual_ms(mut answers: Vec<i64>) -> Option<i64> {
    if answers.len() < MIN_ANSWERS {
        return None;
    }
    answers.sort_unstable();
    Some(answers[answers.len() / 2])
}

/// Whether an answer taking `ms` is slow, given the check's usual time.
pub fn is_slow(ms: i64, usual: Option<i64>) -> bool {
    usual.is_some_and(|usual| {
        ms >= usual.saturating_mul(2) && ms >= usual.saturating_add(SLOW_EXTRA_MS)
    })
}

/// Each check's usual answer time over the last day (only those with enough
/// answers), by address.
pub fn usual_times(db: &Connection, now: i64) -> rusqlite::Result<HashMap<String, i64>> {
    let mut answers = db.prepare(
        "SELECT ms FROM uptime_checks
          WHERE address = ?1 AND at > ?2 AND up = 1 AND ms IS NOT NULL",
    )?;
    let mut usual = HashMap::new();
    for address in super::checked_addresses(db)? {
        let list: Vec<i64> = answers
            .query_map((&address, now - DAY), |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        usual.extend(usual_ms(list).map(|ms| (address, ms)));
    }
    Ok(usual)
}

/// The usual time between two of `beats`, and how long a pause has to be to
/// count as a gap. Too few results to know: none, and the fixed minimum.
fn spacing(beats: &[Beat]) -> (i64, i64) {
    let mut spacing: Vec<i64> = beats
        .windows(2)
        .map(|pair| pair[1].at - pair[0].at)
        .collect();
    spacing.sort_unstable();
    let typical = if spacing.len() >= 3 {
        spacing[spacing.len() / 2]
    } else {
        0
    };
    (typical, typical.saturating_mul(3).max(MIN_GAP_SECONDS))
}

/// How long a check was up and down, and how many of its checks were missed.
/// Time with no results counts as neither.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Measured {
    pub up_seconds: i64,
    pub down_seconds: i64,
    pub missed: i64,
}

/// Measures `beats` (oldest first) over the `window` seconds before `now`.
/// Each result holds until the next one; before a gap, and at the end, for
/// one usual interval at most. The first miss of a run is still up, as the
/// engine sees it; a miss with nothing known before it counts as neither.
pub fn measure(beats: &[Beat], now: i64, window: i64) -> Measured {
    let (typical, gap_over) = spacing(beats);
    let usual_wait = if typical > 0 { typical } else { 60 };
    let start = now - window;
    let mut found = Measured::default();
    let mut missed_before = false;
    let mut known = false;
    for (index, beat) in beats.iter().enumerate() {
        let next = beats.get(index + 1).map(|beat| beat.at);
        let gap_after = next.is_none_or(|next| next - beat.at > gap_over);
        let until = match next {
            Some(next) if !gap_after => next,
            _ => beat.at + usual_wait,
        };
        let seconds = (until.min(now) - beat.at.max(start)).max(0);
        let down = !beat.up && missed_before;
        known |= beat.up || down;
        if down {
            found.down_seconds += seconds;
        } else if known {
            found.up_seconds += seconds;
        }
        if !beat.up && beat.at > start {
            found.missed += 1;
        }
        missed_before = !beat.up && !gap_after;
        known &= !gap_after;
    }
    found
}

/// The line for `beats` (oldest first). An upside-down check (up, with no
/// answer time) draws a normal spike.
pub fn items(beats: &[Beat], usual: Option<i64>) -> Vec<Item> {
    let (_, gap_over) = spacing(beats);
    let mut found = Vec::with_capacity(beats.len());
    let mut missed_before = false;
    let mut last: Option<i64> = None;
    for beat in beats {
        if let Some(before) = last
            && beat.at - before > gap_over
        {
            found.push(Item::Gap {
                from: before,
                to: beat.at,
            });
            missed_before = false;
        }
        let mark = if beat.up {
            missed_before = false;
            if beat.ms.is_some_and(|ms| is_slow(ms, usual)) {
                Mark::Slow
            } else {
                Mark::Spike
            }
        } else if missed_before {
            Mark::Flat
        } else {
            missed_before = true;
            Mark::Bump
        };
        found.push(Item::Beat {
            at: beat.at,
            mark,
            ms: beat.ms,
        });
        last = Some(beat.at);
    }
    found
}

/// How everything was at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overall {
    AllUp,
    /// Some are down, and this many.
    SomeDown(usize),
    /// Every check that isn't paused is down.
    AllDown,
    /// Nothing was recorded.
    Nothing,
}

/// The state of everything over the last `buckets` minutes, oldest first,
/// as `(minute start, state)`. A check's last result counts for ten minutes
/// (checks may be set to run less often than once a minute). Paused checks
/// are left out.
pub fn overall(all: &[&[Beat]], now: i64, buckets: i64) -> Vec<(i64, Overall)> {
    const HOLD: i64 = 600;
    (0..buckets)
        .map(|index| {
            let start = (now / 60 - (buckets - 1 - index)) * 60;
            let end = start + 60;
            let (mut up, mut down) = (0usize, 0usize);
            for beats in all {
                let seen = beats
                    .iter()
                    .rfind(|beat| beat.at < end && end - beat.at <= HOLD);
                match seen {
                    Some(beat) if beat.up => up += 1,
                    Some(_) => down += 1,
                    None => {}
                }
            }
            let state = match (up, down) {
                (0, 0) => Overall::Nothing,
                (_, 0) => Overall::AllUp,
                (0, _) => Overall::AllDown,
                (_, down) => Overall::SomeDown(down),
            };
            (start, state)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn beat(at: i64, up: bool, ms: Option<i64>) -> Beat {
        Beat { at, up, ms }
    }

    fn marks(items: &[Item]) -> Vec<&'static str> {
        items
            .iter()
            .map(|item| match item {
                Item::Beat {
                    mark: Mark::Spike, ..
                } => "spike",
                Item::Beat {
                    mark: Mark::Slow, ..
                } => "slow",
                Item::Beat {
                    mark: Mark::Bump, ..
                } => "bump",
                Item::Beat {
                    mark: Mark::Flat, ..
                } => "flat",
                Item::Gap { .. } => "gap",
            })
            .collect()
    }

    #[test]
    fn all_up_is_spikes_and_one_check_is_one_spike() {
        let beats: Vec<Beat> = (0..5).map(|n| beat(n * 60, true, Some(30))).collect();
        assert_eq!(marks(&items(&beats, None)), ["spike"; 5]);
        assert_eq!(marks(&items(&beats[..1], None)), ["spike"]);
        assert!(items(&[], None).is_empty());
    }

    #[test]
    fn a_first_miss_is_a_bump_and_the_rest_of_the_run_is_flat_until_it_answers() {
        let beats = [
            beat(0, true, Some(30)),
            beat(60, false, None),
            beat(120, false, None),
            beat(180, false, None),
            beat(240, true, Some(31)),
            beat(300, false, None),
            beat(360, true, Some(30)),
        ];
        assert_eq!(
            marks(&items(&beats, None)),
            ["spike", "bump", "flat", "flat", "spike", "bump", "spike"]
        );
    }

    #[test]
    fn slow_needs_twice_the_usual_and_200_ms_more_and_enough_answers() {
        assert_eq!(usual_ms(vec![30; MIN_ANSWERS - 1]), None);
        let usual = usual_ms(vec![30; MIN_ANSWERS]);
        assert_eq!(usual, Some(30));
        assert!(!is_slow(1000, None), "no usual time yet");
        assert!(!is_slow(100, usual), "over twice, but not 200 ms more");
        assert!(!is_slow(229, usual), "200 ms more, but not twice");
        assert!(is_slow(260, usual));
        assert!(!is_slow(400, Some(300)), "400 is not twice 300");
        let beats = [beat(0, true, Some(30)), beat(60, true, Some(900))];
        assert_eq!(marks(&items(&beats, usual)), ["spike", "slow"]);
    }

    #[test]
    fn an_upside_down_check_draws_a_normal_spike() {
        let beats = [beat(0, true, None), beat(60, true, None)];
        assert_eq!(marks(&items(&beats, Some(30))), ["spike", "spike"]);
    }

    #[test]
    fn a_long_pause_is_a_gap_never_up_or_down() {
        let beats = [
            beat(0, true, Some(30)),
            beat(60, true, Some(30)),
            beat(120, true, Some(30)),
            beat(2000, true, Some(30)),
            beat(2060, true, Some(30)),
        ];
        let line = items(&beats, None);
        assert_eq!(
            marks(&line),
            ["spike", "spike", "spike", "gap", "spike", "spike"]
        );
        assert_eq!(
            line[3],
            Item::Gap {
                from: 120,
                to: 2000
            }
        );
        // A miss before a gap doesn't carry its flat line across it.
        let beats = [beat(0, false, None), beat(3000, false, None)];
        assert_eq!(marks(&items(&beats, None)), ["bump", "gap", "bump"]);
    }

    #[test]
    fn time_up_and_down_is_measured_from_real_results_only() {
        // Up for five minutes, then three misses: the first is a retry, the
        // next two are down; then it answers again.
        let beats: Vec<Beat> = (0..9)
            .map(|n| beat(n * 60, !(5..8).contains(&n), None))
            .collect();
        assert_eq!(
            measure(&beats, 540, DAY),
            Measured {
                up_seconds: 7 * 60,
                down_seconds: 2 * 60,
                missed: 3
            }
        );
        // Hours with no results are neither up nor down.
        assert_eq!(measure(&beats, 40_000, DAY).up_seconds, 7 * 60);
        // Only what is inside the window counts.
        assert_eq!(
            measure(&beats, 540, 120),
            Measured {
                up_seconds: 60,
                down_seconds: 60,
                missed: 0
            }
        );
        // One miss with nothing before it says nothing yet.
        assert_eq!(
            measure(&beats[5..6], 340, DAY),
            Measured {
                missed: 1,
                ..Measured::default()
            }
        );
        assert_eq!(measure(&[], 540, DAY), Measured::default());
    }

    #[test]
    fn everything_up_some_down_all_down_and_nothing() {
        let now = 10_000;
        let up = [beat(now - 30, true, Some(5))];
        let down = [beat(now - 30, false, None)];
        let none: [Beat; 0] = [];
        let state = |all: &[&[Beat]]| overall(all, now, 1)[0].1;
        assert_eq!(state(&[&up, &up]), Overall::AllUp);
        assert_eq!(state(&[&up, &down, &down]), Overall::SomeDown(2));
        assert_eq!(state(&[&down, &down]), Overall::AllDown);
        assert_eq!(state(&[&none]), Overall::Nothing);
        assert_eq!(state(&[]), Overall::Nothing);
        // A result counts for ten minutes, then the line has a gap.
        let old = [beat(now - 900, true, Some(5))];
        assert_eq!(state(&[&old]), Overall::Nothing);
        assert_eq!(overall(&[&up], now, 60).len(), 60);
    }

    #[test]
    fn usual_times_come_from_the_last_day_of_answers() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        for n in 0..MIN_ANSWERS as i64 {
            db.execute(
                "INSERT INTO uptime_checks (address, at, up, ms) VALUES ('http://a', ?1, 1, 40)",
                [100_000 + n],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO uptime_checks (address, at, up, ms) VALUES ('http://b', 100000, 1, 40)",
            [],
        )
        .unwrap();
        let usual = usual_times(&db, 100_100).unwrap();
        assert_eq!(usual.get("http://a"), Some(&40));
        assert_eq!(usual.get("http://b"), None, "too few answers");
    }
}
