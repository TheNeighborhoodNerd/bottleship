//! What Bottleship Home shows besides its tiles: the greeting and whether
//! each service answers. The admin's boxes and the facts behind them moved
//! to the overview on Dashboards (#323): [`super::overview`] draws them and
//! [`crate::overview`] works them out; they are named here too until Home
//! stops showing them.

use maud::{Markup, html};

pub use super::overview::{Boxes, boxes, draw};
pub use crate::overview::state_of;
use crate::web::text::Text;
use crate::web::ui::Ui;

/// "Good evening", by the site's own clock.
pub fn greeting(hour: i8) -> Text {
    match hour {
        5..=11 => Text::HomeGoodMorning,
        12..=17 => Text::HomeGoodAfternoon,
        _ => Text::HomeGoodEvening,
    }
}

/// The hour where the site is.
pub fn hour_at(ui: &Ui, now: i64) -> i8 {
    jiff::Timestamp::from_second(now)
        .map(|at| at.to_zoned_datetime(ui.time_zone.clone()).hour())
        .unwrap_or(12)
}

/// The dot on a tile: green and round when the service answers, a magenta
/// diamond when it doesn't (never by colour alone), with words for screen
/// readers.
pub fn dot(ui: &Ui, up: Option<bool>) -> Markup {
    html! {
        @match up {
            Some(true) => span.service-dot.is-up { span.visually-hidden { (ui.t(Text::HomeServiceUp)) } },
            Some(false) => span.service-dot.is-down { span.visually-hidden { (ui.t(Text::HomeServiceDown)) } },
            None => {}
        }
    }
}

/// "8 services, all reachable": only services this person sees and a check
/// watches are counted. Empty when none is.
pub fn summary(ui: &Ui, states: &[Option<bool>]) -> Option<String> {
    let reachable = crate::overview::reachable(states);
    if reachable.watched == 0 {
        return None;
    }
    let services = ui.t(Text::HomeServices {
        count: reachable.watched,
    });
    let answer = if reachable.trouble() {
        ui.t(Text::HomeNotReachable {
            count: reachable.down,
        })
    } else {
        ui.t(Text::HomeAllReachable)
    };
    Some(
        ui.t_with(Text::HomeSummary, &services)
            .replacen("{}", &answer, 1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_greeting_follows_the_hour() {
        assert_eq!(greeting(5), Text::HomeGoodMorning);
        assert_eq!(greeting(12), Text::HomeGoodAfternoon);
        assert_eq!(greeting(18), Text::HomeGoodEvening);
        assert_eq!(greeting(2), Text::HomeGoodEvening);
    }
}
