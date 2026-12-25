#![allow(clippy::unwrap_used)]
use super::*;

fn series(counts: &[i64], has_views: bool) -> Series {
    Series {
        points: counts
            .iter()
            .enumerate()
            .map(|(n, count)| Point {
                day: format!("2026-12-{:02}", n + 1),
                views: *count,
                visitors: *count,
                ..Point::default()
            })
            .collect(),
        before: Point::default(),
        has_views,
        has_split: false,
    }
}

#[test]
fn up_and_down_in_whole_percent_and_nothing_before_means_no_number() {
    assert_eq!(change_percent(150, 100), Some(50));
    assert_eq!(change_percent(50, 100), Some(-50));
    assert_eq!(change_percent(100, 100), Some(0));
    assert_eq!(change_percent(1, 3), Some(-67));
    assert_eq!(change_percent(2, 3), Some(-33));
    assert_eq!(change_percent(5, 0), None);
    assert_eq!(change_percent(0, 4), Some(-100));
}

#[test]
fn totals_busiest_day_and_what_is_graphed() {
    let s = series(&[3, 0, 9, 9, 2], true);
    assert_eq!(s.total().views, 23);
    // The earlier day wins a tie.
    assert_eq!(s.busiest(), Some(("2026-12-03", 9)));
    assert_eq!(
        series(&[0, 0], true).busiest(),
        None,
        "no visits, no busiest day"
    );
    let mut visitors_only = series(&[1, 4], false);
    visitors_only.points[1].views = 0;
    assert_eq!(
        visitors_only.graphed(&visitors_only.points[1]),
        4,
        "visitors where views aren't kept"
    );
}
