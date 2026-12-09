//! Admin → Visitors (roadmap step 22, f17): private visitor counts. The
//! last 30 days, the top pages for 7, 30 or 90 days, and the promise in
//! plain words: what is counted, what isn't, no cookies, nothing personal.

use axum::response::Response;
use maud::html;

use crate::auth::AdminSession;
use crate::visits::{Facet, PLACE_BOTTLESHIP, Totals};
use crate::web::pages::admin::table_box;
use crate::web::pages::common::server_error;
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, notice, page, spaced};
use crate::web::{Context, now};

/// The ranges offered for the top pages.
const RANGES: [i64; 3] = [7, 30, 90];

/// `GET /admin/visits`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let days = context
        .query
        .get("days")
        .and_then(|days| days.parse::<i64>().ok())
        .filter(|days| RANGES.contains(days))
        .unwrap_or(30);
    let report = match context
        .state
        .visits
        .report(&context.state.db, now(), days)
        .await
    {
        Ok(report) => report,
        Err(error) => return server_error(error),
    };
    // One place (`bottleship`, `site:…`, `app:…`) or all (#460).
    let chosen = context
        .query
        .get("place")
        .filter(|place| !place.is_empty() && place.len() <= 300)
        .map(str::to_string);
    let breakdown = match context
        .state
        .visits
        .breakdown(&context.state.db, now(), days, chosen.clone())
        .await
    {
        Ok(breakdown) => breakdown,
        Err(error) => return server_error(error),
    };
    let knows_countries = context.state.visits.knows_countries();
    let ui = Ui::current();
    let most = report
        .days
        .iter()
        .map(|day| day.totals.views)
        .max()
        .unwrap_or(0)
        .max(1);
    let counted = report.days.iter().any(|day| day.totals.views > 0);
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::VisitsTitle), crate::web::ui::PageHead::lead(ui.t(Text::VisitsIntro))))
        @if report.full {
            (notice(&ui, NoticeKind::Important, Text::VisitsFullNotice))
        }

        // Before the first visit, one box instead of 30 rows of zeros (#201).
        @if !counted {
            (crate::web::ui::empty_state(&ui, Text::VisitsNone, Text::VisitsNoneHow, None))
        } @else {
        h2 #visits-days { (ui.t(Text::VisitsDaysHeading)) }
        (table_box("visits-days", html! {
            table {
                thead {
                    tr {
                        th scope="col" { (ui.t(Text::VisitsColumnDay)) }
                        th scope="col" { (ui.t(Text::VisitsColumnViews)) }
                        th scope="col" { (ui.t(Text::VisitsColumnSignedIn)) }
                        th scope="col" { (ui.t(Text::VisitsColumnOthers)) }
                        th scope="col" { span.visually-hidden { (ui.t(Text::VisitsColumnBar)) } }
                    }
                }
                tbody {
                    @for day in &report.days {
                        tr {
                            th.date scope="row" { (day.day) }
                            td { (day.totals.views) }
                            td { (day.totals.signed_in) }
                            td { (day.totals.others) }
                            td {
                                meter.day-bar min="0" max=(most) value=(day.totals.views) {
                                    (day.totals.views)
                                }
                            }
                        }
                    }
                }
            }
        }))
        }

        h2 #visits-top { (ui.t(Text::VisitsTopHeading)) }
        // The same tabs as every page with views (ui::tabs, #234).
        @let links: Vec<(String, Text)> = RANGES.iter().map(|range| (crate::visits::range_link(*range), Text::VisitsRange { days: *range })).collect();
        @let tabs: Vec<(&str, Text)> = links.iter().map(|(link, text)| (link.as_str(), *text)).collect();
        (crate::web::ui::tabs(&ui, Text::VisitsRangesLabel, &tabs, &crate::visits::range_link(days)))
        @if report.top.is_empty() {
            // The box above already says so when nothing was counted lately.
            @if counted { p { (ui.t(Text::VisitsNone)) } }
        } @else {
            (table_box("visits-top", html! {
                table {
                    thead {
                        tr {
                            th scope="col" { (ui.t(Text::VisitsColumnPage)) }
                            th scope="col" { (ui.t(Text::VisitsColumnViews)) }
                            th scope="col" { (ui.t(Text::VisitsColumnSignedIn)) }
                            th scope="col" { (ui.t(Text::VisitsColumnOthers)) }
                        }
                    }
                    tbody {
                        @for page_row in &report.top {
                            @let Totals { views, signed_in, others } = page_row.totals;
                            tr {
                                th scope="row" {
                                    (spaced(&place_name(&ui, &page_row.place), &page_row.path))
                                }
                                td { (views) }
                                td { (signed_in) }
                                td { (others) }
                            }
                        }
                    }
                }
            }))
            p.hint { (ui.t(Text::VisitsTopHint)) }
        }

        h2 #visits-from { (ui.t(Text::VisitsBreakdownHeading)) }
        p { (ui.t(Text::VisitsBreakdownIntro)) }
        form.row-tools method="get" action="/admin/visits" {
            input type="hidden" name="days" value=(days);
            label for="place" { (ui.t(Text::VisitsBreakdownPlace)) }
            select.text-input #place name="place" {
                option value="" selected[chosen.is_none()] { (ui.t(Text::VisitsBreakdownAllPlaces)) }
                @for place in &breakdown.places {
                    option value=(place) selected[chosen.as_deref() == Some(place.as_str())] { (place_name(&ui, place)) }
                }
            }
            button.button.button-secondary type="submit" { (ui.t(Text::VisitsBreakdownShow)) }
        }
        @if breakdown.facets.is_empty() {
            p { (ui.t(Text::VisitsBreakdownNone)) }
        } @else {
            div.visits-breakdowns {
                @for (facet, values) in &breakdown.facets {
                    @let id = format!("visits-{}", facet.key());
                    section.visits-breakdown aria-labelledby=(id) {
                        h3 id=(id) { (ui.t(facet_name(*facet))) }
                        (table_box(&format!("{id}-table"), html! {
                            table {
                                thead {
                                    tr {
                                        th scope="col" { (ui.t(facet_name(*facet))) }
                                        th scope="col" { (ui.t(Text::VisitsColumnVisitors)) }
                                    }
                                }
                                tbody {
                                    @for (value, visitors) in values {
                                        tr {
                                            th scope="row" { (value_name(&ui, *facet, value)) }
                                            td { (visitors) }
                                        }
                                    }
                                }
                            }
                        }))
                    }
                }
            }
            p.hint {
                @if knows_countries {
                    (ui.t(Text::VisitsCountriesCredit))
                    br;
                    a href="https://db-ip.com" { (ui.t(Text::VisitsCountriesCreditLink)) }
                } @else {
                    (ui.t(Text::VisitsCountriesMissing))
                }
            }
        }

        h2 { (ui.t(Text::VisitsPromiseHeading)) }
        ul {
            li { (ui.t(Text::VisitsPromiseCounted)) }
            li { (ui.t(Text::VisitsPromiseNot)) }
            li { (ui.t(Text::VisitsPromiseNoCookies)) }
            li { (ui.t(Text::VisitsPromiseSalt)) }
            li { (ui.t(Text::VisitsPromiseRestart)) }
            li { (ui.t(Text::VisitsPromiseKept)) }
        }
    };
    page(&ui, Text::VisitsTitle, false, main)
}

fn facet_name(facet: Facet) -> Text {
    match facet {
        Facet::Source => Text::VisitsFacetSource,
        Facet::UtmSource => Text::VisitsFacetUtmSource,
        Facet::UtmCampaign => Text::VisitsFacetUtmCampaign,
        Facet::Browser => Text::VisitsFacetBrowser,
        Facet::System => Text::VisitsFacetSystem,
        Facet::Device => Text::VisitsFacetDevice,
        Facet::Entry => Text::VisitsFacetEntry,
        Facet::Country => Text::VisitsFacetCountry,
    }
}

/// A counted value, in words where it is one of Bottleship's own.
fn value_name(ui: &Ui, facet: Facet, value: &str) -> String {
    let own = match value {
        crate::visits::DIRECT => Some(Text::VisitsValueDirect),
        crate::visits::HOME => Some(Text::VisitsValueHome),
        crate::visits::UNKNOWN => Some(Text::VisitsValueUnknown),
        crate::visits::OTHER_PATH => Some(Text::VisitsValueOther),
        _ => None,
    };
    match own {
        Some(text) => ui.t(text).into_owned(),
        None if facet == Facet::Country => crate::visits::country::name(value)
            .unwrap_or(value)
            .to_string(),
        None => value.to_string(),
    }
}

/// A stored place, in words: `bottleship`, `site:blog.example.com`, `app:tv.example.com`.
fn place_name(ui: &Ui, place: &str) -> String {
    if place == PLACE_BOTTLESHIP {
        ui.t(Text::VisitsPlaceBottleship).into_owned()
    } else if let Some(address) = place.strip_prefix("site:") {
        ui.t_with(Text::VisitsPlaceWebsite, address)
    } else if let Some(address) = place.strip_prefix("app:") {
        ui.t_with(Text::VisitsPlaceApp, address)
    } else {
        place.to_string()
    }
}
