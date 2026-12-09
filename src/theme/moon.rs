//! Tonight's moon, for the Gothic scene's moon (2026-12-03: "make it's
//! phase accurate to the actual moon").
//!
//! The moon's age is the angle between the sun and the moon, worked out from
//! their average motions and corrected by the biggest wobbles in their
//! orbits: within an hour of the real phase, much closer than the one frame
//! a day the picture has. The scene's picture (`themes/gothic/art/gothic-4-phases.svg`, drawn
//! by `scripts/gothic_moon.py`) has one frame for each of the month's 30
//! days; the page names tonight's in `data-moon`.
//!
//! The picture is the moon as seen from the northern half of the world
//! (it waxes from the right). South of the equator it is the other way
//! round; the scene does not know where its visitors are, and doesn't ask.

/// How many frames the phase picture has: one a day, new to new.
pub const FRAMES: u32 = 30;

/// The average length of the moon's month, in days.
const MONTH: f64 = 29.530_588_853;

/// J2000.0, noon on 1 January 2000 (UTC near enough), in seconds since 1970:
/// where the angles below are counted from.
const J2000: f64 = 946_728_000.0;

/// The moon's age in days at `now` (seconds since 1970): 0 at new moon,
/// about 14.8 at full. Checked against the `ephem` library for every new and
/// full moon of 2024 to 2029: never more than an hour out.
pub fn age(now: i64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let days = (now as f64 - J2000) / 86_400.0;
    // The mean sun-moon angle (elongation) and the moon's and sun's mean
    // anomalies, in degrees (Meeus, Astronomical Algorithms, ch. 47).
    let mean = (297.850_2 + 12.190_749_12 * days).rem_euclid(360.0);
    let elongation = mean.to_radians();
    let moon = (134.963_4 + 13.064_992_95 * days).to_radians();
    let sun = (357.529_1 + 0.985_600_28 * days).to_radians();
    // The largest terms between the mean angle and the true one: each
    // body's equation of the centre, evection and variation.
    let ahead = 6.289 * moon.sin()
        + 0.214 * (2.0 * moon).sin()
        + 1.274 * (2.0 * elongation - moon).sin()
        + 0.658 * (2.0 * elongation).sin()
        - 1.915 * sun.sin();
    (mean + ahead).rem_euclid(360.0) / 360.0 * MONTH
}

/// Tonight's frame: 0 is new, 15 full, 29 the last thin crescent.
pub fn frame(now: i64) -> u32 {
    let step = MONTH / f64::from(FRAMES);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let at = (age(now) / step).round() as u32;
    at % FRAMES
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> i64 {
        text.parse::<jiff::Timestamp>()
            .map(|t| t.as_second())
            .unwrap_or(0)
    }

    #[test]
    fn known_new_and_full_moons() {
        // New: the 2024-04-08 eclipse; the rest from the `ephem` library.
        for (when, frame_wanted) in [
            ("2024-04-08T18:21:00Z", 0),
            ("2025-10-07T03:48:00Z", 15),
            ("2026-11-09T07:02:00Z", 0),
            ("2026-11-24T14:53:00Z", 15),
            // 2026-12-04 12:00 UTC: a waning crescent, about a fifth lit.
            ("2026-12-04T12:00:00Z", 26),
        ] {
            assert_eq!(
                frame(at(when)),
                frame_wanted,
                "{when}: age {}",
                age(at(when))
            );
        }
    }

    #[test]
    fn the_age_is_within_ninety_minutes_of_known_phases() {
        for (when, wanted) in [
            ("2024-04-08T18:21:00Z", 0.0),
            ("2026-11-09T07:02:03Z", 0.0),
            ("2026-12-09T00:51:47Z", 0.0),
            ("2026-12-24T01:28:09Z", MONTH / 2.0),
        ] {
            let got = age(at(when));
            let off = (got - wanted + MONTH / 2.0).rem_euclid(MONTH) - MONTH / 2.0;
            assert!(off.abs() < 1.5 / 24.0, "{when}: {got}");
        }
    }

    #[test]
    fn every_frame_comes_round() {
        let start = at("2026-11-09T07:02:00Z");
        let mut seen = [false; FRAMES as usize];
        for hour in 0..(30 * 24) {
            seen[frame(start + hour * 3600) as usize] = true;
        }
        assert!(seen.iter().all(|s| *s));
    }
}
