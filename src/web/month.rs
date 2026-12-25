//! The calendar widget's month grid (Homarr parity): the month of today, the
//! weeks that touch it, a dot and the titles under each day that has events.
//! Pure: a moment, a zone and the events in, plain cells out; the page only
//! draws them. Words (month, weekdays) come from the date library in English.

use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

/// Most titles named inside one day's cell; the rest are counted.
pub const TITLES_PER_DAY: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Day {
    pub number: i8,
    /// `2026-12-11`, for the `datetime` attribute and for tests.
    pub date: String,
    pub in_month: bool,
    pub today: bool,
    pub titles: Vec<String>,
    /// How many events there are in all (titles may be fewer).
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Month {
    /// `December 2026`.
    pub title: String,
    /// The seven column heads, in order (`Mon` … `Sun`).
    pub weekdays: Vec<String>,
    pub weeks: Vec<Vec<Day>>,
}

/// The month `now` falls in, in `zone`, with `events` (moment, title) placed
/// on their days. `monday_first` picks the first column.
pub fn month(now: i64, zone: &TimeZone, events: &[(i64, String)], monday_first: bool) -> Month {
    let today = day_of(now, zone);
    let first = Date::new(today.year(), today.month(), 1).unwrap_or(today);
    let start_day = if monday_first {
        Weekday::Monday
    } else {
        Weekday::Sunday
    };
    // Back up to the first column.
    let back = i64::from(offset_from(first.weekday(), start_day));
    let mut cursor = first.checked_sub(back.days()).unwrap_or(first);
    let on = |date: Date| -> (Vec<String>, usize) {
        let mut titles = Vec::new();
        let mut count = 0;
        for (at, title) in events {
            if day_of(*at, zone) == date {
                count += 1;
                if titles.len() < TITLES_PER_DAY {
                    titles.push(title.clone());
                }
            }
        }
        (titles, count)
    };
    let mut weeks = Vec::new();
    loop {
        let mut week = Vec::with_capacity(7);
        for _ in 0..7 {
            let (titles, count) = on(cursor);
            week.push(Day {
                number: cursor.day(),
                date: cursor.to_string(),
                in_month: cursor.month() == first.month(),
                today: cursor == today,
                titles,
                count,
            });
            cursor = cursor.checked_add(1.day()).unwrap_or(cursor);
        }
        weeks.push(week);
        // Stop after the week that holds the month's last day.
        if cursor.month() != first.month() || weeks.len() >= 6 {
            break;
        }
    }
    let heads = (0..7)
        .filter_map(|step| {
            let date = Date::new(2024, 1, 1).ok()?; // a Monday
            let shift = i64::from(offset_from(start_day, Weekday::Monday)) + step;
            let day = date.checked_add(shift.days()).ok()?;
            jiff::fmt::strtime::format("%a", day).ok()
        })
        .collect();
    Month {
        title: jiff::fmt::strtime::format("%B %Y", first).unwrap_or_default(),
        weekdays: heads,
        weeks,
    }
}

fn day_of(seconds: i64, zone: &TimeZone) -> Date {
    Timestamp::from_second(seconds.max(0))
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned_datetime(zone.clone())
        .date()
}

/// Days from `start` forward to `day` (0 to 6).
fn offset_from(day: Weekday, start: Weekday) -> i8 {
    (day.to_monday_zero_offset() - start.to_monday_zero_offset()).rem_euclid(7)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-11 12:00 UTC (a Friday).
    const NOW: i64 = 1_797_000_000;

    fn date_of(week: usize, column: usize, m: &Month) -> String {
        m.weeks[week][column].date.clone()
    }

    #[test]
    fn december_2026_starts_on_a_tuesday_and_has_five_weeks() {
        let m = month(NOW, &TimeZone::UTC, &[], true);
        assert_eq!(m.title, "December 2026");
        assert_eq!(
            m.weekdays,
            ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
        );
        assert_eq!(date_of(0, 0, &m), "2026-11-30");
        assert_eq!(date_of(0, 1, &m), "2026-12-01");
        assert!(!m.weeks[0][0].in_month);
        assert_eq!(m.weeks.len(), 5);
        assert_eq!(date_of(4, 6, &m), "2027-01-03");
    }

    #[test]
    fn sunday_first_moves_the_columns() {
        let m = month(NOW, &TimeZone::UTC, &[], false);
        assert_eq!(m.weekdays[0], "Sun");
        assert_eq!(date_of(0, 0, &m), "2026-11-29");
    }

    #[test]
    fn events_sit_on_their_day_and_extra_ones_are_counted() -> Result<(), &'static str> {
        let day = NOW - NOW.rem_euclid(86_400); // midnight UTC of today
        let events: Vec<(i64, String)> = (0..5)
            .map(|n| (day + 3600 * (n + 1), format!("e{n}")))
            .collect();
        let m = month(NOW, &TimeZone::UTC, &events, true);
        let today = m.weeks.iter().flatten().find(|d| d.today).ok_or("today")?;
        assert_eq!(today.date, "2026-12-11");
        assert_eq!(today.count, 5);
        assert_eq!(today.titles.len(), TITLES_PER_DAY);
        Ok(())
    }
}
