//! The Visits page's graph and number boxes: one day-by-day series for the
//! whole install, one place, one page, or one counted value (a country, a
//! browser...), and the period before it for "up or down". Only what is
//! already counted: a filter never combines two things, because Bottleship
//! doesn't keep which visitor did what together.

use std::collections::HashMap;

use super::{AuthError, Db, Facet, Visits, day_name};

/// Signs for up and down.
pub const UP: &str = "\u{25B2}";
pub const DOWN: &str = "\u{25BC}";

/// Text safe to put in a link.
pub fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `name: value`.
pub fn labelled(name: &str, value: &str) -> String {
    format!("{name}: {value}")
}

/// What the numbers are narrowed to. One at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filter {
    Nothing,
    /// One page of one place.
    Page {
        place: String,
        path: String,
    },
    /// One counted value, such as a country.
    Value {
        facet: Facet,
        value: String,
    },
}

/// One day's numbers, or the sum of a period (then `day` is empty).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Point {
    pub day: String,
    pub views: i64,
    pub visitors: i64,
    pub signed_in: i64,
    pub others: i64,
}

impl Point {
    fn add(&mut self, other: &Self) {
        self.views += other.views;
        self.visitors += other.visitors;
        self.signed_in += other.signed_in;
        self.others += other.others;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    /// The days asked for, oldest first, empty days too.
    pub points: Vec<Point>,
    /// The same number of days just before, added up.
    pub before: Point,
    /// Page views are counted for this (not for a country or a browser).
    pub has_views: bool,
    /// Signed-in and other visitors are told apart.
    pub has_split: bool,
}

impl Series {
    pub fn total(&self) -> Point {
        let mut sum = Point::default();
        for point in &self.points {
            sum.add(point);
        }
        sum
    }

    /// The number the graph draws: views, or visitors where views aren't kept.
    pub fn graphed(&self, point: &Point) -> i64 {
        if self.has_views {
            point.views
        } else {
            point.visitors
        }
    }

    /// The day with the most, and how many.
    pub fn busiest(&self) -> Option<(&str, i64)> {
        self.points
            .iter()
            .map(|point| (point.day.as_str(), self.graphed(point)))
            .filter(|(_, count)| *count > 0)
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
    }
}

/// How much `now` is up or down from `before`, in whole percent. `None`
/// when there was nothing before to compare with.
pub fn change_percent(now: i64, before: i64) -> Option<i64> {
    if before <= 0 {
        return None;
    }
    // Rounded to the nearest whole percent, away from zero on a half.
    let scaled = (now - before) * 100;
    let half = before / 2;
    Some(if scaled >= 0 {
        (scaled + half) / before
    } else {
        (scaled - half) / before
    })
}

impl Visits {
    /// Day by day for the last `days` days and the same number before,
    /// narrowed to `place` (when given) and `filter`.
    pub async fn series(
        &self,
        db: &Db,
        now: i64,
        days: i64,
        place: Option<String>,
        filter: Filter,
    ) -> Result<Series, AuthError> {
        self.flush(db, now).await?;
        let zone = self.lock().zone.clone();
        let names: Vec<String> = (0..days * 2)
            .map(|index| day_name(now - (days * 2 - 1 - index) * 86_400, &zone))
            .collect();
        let (first, last) = (
            names.first().cloned().unwrap_or_default(),
            names.last().cloned().unwrap_or_default(),
        );
        let has_views = !matches!(filter, Filter::Value { .. });
        let has_split = match &filter {
            Filter::Nothing => place.is_none(),
            Filter::Page { .. } => true,
            Filter::Value { .. } => false,
        };
        let found = db
            .read(move |connection| {
                let mut by_day: HashMap<String, Point> = HashMap::new();
                let mut put = |day: String, update: &dyn Fn(&mut Point)| {
                    let point = by_day.entry(day.clone()).or_insert_with(|| Point {
                        day,
                        ..Point::default()
                    });
                    update(point);
                };
                match (&filter, &place) {
                    (Filter::Page { place, path }, _) => {
                        let mut statement = connection.prepare(
                            "SELECT day, views, signed_in, others FROM visits_daily
                             WHERE place = ?1 AND path = ?2 AND day >= ?3 AND day <= ?4",
                        )?;
                        for row in statement.query_map((place, path, &first, &last), |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, i64>(1)?,
                                row.get::<_, i64>(2)?,
                                row.get::<_, i64>(3)?,
                            ))
                        })? {
                            let (day, views, signed_in, others) = row?;
                            put(day, &|point| {
                                point.views = views;
                                point.signed_in = signed_in;
                                point.others = others;
                                point.visitors = signed_in + others;
                            });
                        }
                    }
                    (Filter::Nothing, None) => {
                        let mut statement = connection.prepare(
                            "SELECT day, views, signed_in, others FROM visits_daily
                             WHERE place = '*' AND path = '*' AND day >= ?1 AND day <= ?2",
                        )?;
                        for row in statement.query_map((&first, &last), |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, i64>(1)?,
                                row.get::<_, i64>(2)?,
                                row.get::<_, i64>(3)?,
                            ))
                        })? {
                            let (day, views, signed_in, others) = row?;
                            put(day, &|point| {
                                point.views = views;
                                point.signed_in = signed_in;
                                point.others = others;
                                point.visitors = signed_in + others;
                            });
                        }
                    }
                    (Filter::Nothing, Some(place)) => {
                        // Views add up over the place's pages; visitors are
                        // counted once a day per place under any one facet.
                        let mut views = connection.prepare(
                            "SELECT day, SUM(views) FROM visits_daily
                             WHERE place = ?1 AND day >= ?2 AND day <= ?3 GROUP BY day",
                        )?;
                        for row in views.query_map((place, &first, &last), |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                        })? {
                            let (day, count) = row?;
                            put(day, &|point| point.views = count);
                        }
                        let mut visitors = connection.prepare(
                            "SELECT day, SUM(visitors) FROM visits_details
                             WHERE place = ?1 AND facet = 'device' AND day >= ?2 AND day <= ?3
                             GROUP BY day",
                        )?;
                        for row in visitors.query_map((place, &first, &last), |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                        })? {
                            let (day, count) = row?;
                            put(day, &|point| point.visitors = count);
                        }
                    }
                    (Filter::Value { facet, value }, place) => {
                        let mut statement = connection.prepare(
                            "SELECT day, SUM(visitors) FROM visits_details
                             WHERE facet = ?1 AND value = ?2 AND (?3 IS NULL OR place = ?3)
                               AND day >= ?4 AND day <= ?5 GROUP BY day",
                        )?;
                        for row in statement.query_map(
                            (facet.key(), value, place.as_deref(), &first, &last),
                            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
                        )? {
                            let (day, count) = row?;
                            put(day, &|point| point.visitors = count);
                        }
                    }
                }
                Ok(by_day)
            })
            .await
            .map_err(AuthError::Db)?;
        let mut points: Vec<Point> = names
            .iter()
            .map(|name| {
                found.get(name).cloned().unwrap_or_else(|| Point {
                    day: name.clone(),
                    ..Point::default()
                })
            })
            .collect();
        let current = points.split_off(points.len() / 2);
        let mut before = Point::default();
        for point in &points {
            before.add(point);
        }
        Ok(Series {
            points: current,
            before,
            has_views,
            has_split,
        })
    }
}

#[cfg(test)]
#[path = "series_tests.rs"]
mod tests;
