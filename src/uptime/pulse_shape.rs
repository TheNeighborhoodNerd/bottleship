//! The pulse's geometry (`uptime::pulse` decides what each result looks
//! like; `web::pages::pulse` draws it): the paths of the SVG, in the
//! picture's own units. Kept apart from the page so its path words aren't
//! screen words.

use super::pulse::{Item, Mark, Overall};

/// How wide one result is, in the picture's own units, and how tall it all is.
pub const UNIT: f64 = 8.0;
pub const HEIGHT: f64 = 32.0;
pub const BASE: f64 = 24.0;
/// A gap is this many units wide.
pub const GAP_UNITS: f64 = 2.0;
/// A result newer than this many seconds gets the glow.
pub const FRESH_SECONDS: i64 = 90;

/// The shape of one result, along its unit's width: `(across, up)` points
/// from the baseline, `up` positive going up.
pub fn shape(mark: Mark) -> &'static [(f64, f64)] {
    match mark {
        // The small wave before, the sharp beat with its dips, the wave after
        // (the heartbeat of 2026-12-14; `static/monitor.js` draws the same).
        Mark::Spike => &[
            (0.0, 0.0),
            (0.8, 0.0),
            (1.4, 2.5),
            (1.9, 0.0),
            (2.4, 0.0),
            (2.7, -2.3),
            (3.2, 21.0),
            (3.6, -6.3),
            (4.1, 0.0),
            (4.4, 0.0),
            (5.3, 4.8),
            (6.4, 0.0),
            (8.0, 0.0),
        ],
        // Lower and wider.
        Mark::Slow => &[(0.0, 0.0), (1.4, 0.0), (3.1, 8.4), (5.2, 0.0), (8.0, 0.0)],
        // One tiny bump.
        Mark::Bump => &[(0.0, 0.0), (2.6, 0.0), (3.5, 3.8), (4.5, 0.0), (8.0, 0.0)],
        Mark::Flat => &[(0.0, 0.0), (8.0, 0.0)],
    }
}

pub fn class_of(mark: Mark) -> &'static str {
    match mark {
        Mark::Spike => "pulse-spike",
        Mark::Slow => "pulse-slow",
        Mark::Bump => "pulse-bump",
        Mark::Flat => "pulse-flat",
    }
}

/// The class of one result's bar.
pub fn bar_class(mark: Mark) -> &'static str {
    match mark {
        Mark::Spike => "beat-up",
        Mark::Slow => "beat-slow",
        Mark::Bump => "beat-retry",
        Mark::Flat => "beat-down",
    }
}

/// One path: its class and the `d` of consecutive results.
pub struct Run {
    pub class: &'static str,
    pub d: String,
}

pub fn point(x: f64, up: f64) -> String {
    format!("{x:.1},{:.1}", BASE - up)
}

/// The paths for `items`, and the width they need. Consecutive results of one
/// look are one path; a gap starts a new one.
pub fn runs(items: &[Item]) -> (Vec<Run>, f64) {
    let mut found: Vec<Run> = Vec::new();
    let mut x = 0.0;
    let mut open = false;
    for item in items {
        match item {
            Item::Gap { .. } => {
                x += GAP_UNITS * UNIT;
                open = false;
            }
            Item::Beat { mark, .. } => {
                let class = class_of(*mark);
                let continues = open && found.last().is_some_and(|run| run.class == class);
                if !continues {
                    found.push(Run {
                        class,
                        d: String::new(),
                    });
                }
                if let Some(run) = found.last_mut() {
                    for (index, (across, up)) in shape(*mark).iter().enumerate() {
                        // A continuing path already ends where this one starts.
                        if continues && index == 0 {
                            continue;
                        }
                        let step = if run.d.is_empty() { "M" } else { "L" };
                        run.d
                            .push_str(&format!("{step}{} ", point(x + across, *up)));
                    }
                }
                open = true;
                x += UNIT;
            }
        }
    }
    (found, x.max(UNIT))
}

/// The picture's `viewBox` for a line `width` units wide.
pub fn view_box(width: f64) -> String {
    format!("0 0 {width:.1} {HEIGHT}")
}

/// A flat line right across, for a paused check.
pub fn flat_across(width: f64) -> String {
    format!("M0,{BASE} L{width:.1},{BASE}")
}

/// The wide line for everything: the beating path, the flat path, the x of
/// each red dot, and the width.
pub struct Wide {
    pub beating: String,
    pub flat: String,
    pub dots: Vec<f64>,
    pub width: f64,
}

pub fn wide(moments: &[(i64, Overall)]) -> Wide {
    let mut beating = String::new();
    let mut flat = String::new();
    let mut dots = Vec::new();
    let mut open = false;
    let mut x = 0.0;
    for (_, state) in moments {
        match state {
            Overall::Nothing => open = false,
            Overall::AllDown => {
                for (index, (across, up)) in shape(Mark::Flat).iter().enumerate() {
                    let step = if index == 0 { "M" } else { "L" };
                    flat.push_str(&format!("{step}{} ", point(x + across, *up)));
                }
                open = false;
            }
            Overall::AllUp | Overall::SomeDown(_) => {
                for (index, (across, up)) in shape(Mark::Spike).iter().enumerate() {
                    if index == 0 && open {
                        continue;
                    }
                    let step = if beating.is_empty() || (index == 0 && !open) {
                        "M"
                    } else {
                        "L"
                    };
                    beating.push_str(&format!("{step}{} ", point(x + across, *up)));
                }
                if matches!(state, Overall::SomeDown(_)) {
                    dots.push(x + 3.2);
                }
                open = true;
            }
        }
        x += UNIT;
    }
    Wide {
        beating,
        flat,
        dots,
        width: (moments.len() as f64 * UNIT).max(UNIT),
    }
}
