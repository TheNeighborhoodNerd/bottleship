//! Admin → Map: where visitors come from, by country. Counts come from the
//! Visitors page's own totals (no new data kept); the picture is the
//! shipped world map, drawn by the server, with every number also in a table.
//! With a script and WebGL the same countries are drawn as a globe (cobe,
//! `static/map-globe.js`); the page works the same without them.

use axum::response::Response;
use maud::html;

use crate::auth::AdminSession;
use crate::boards::world_map::{GLOBE_LEAST_VISITS, WORLD, globe_json, globe_points, shade};
use crate::web::pages::admin::table_box;
use crate::web::pages::common::server_error;
use crate::web::text::Text;
use crate::web::ui::{PageHead, Ui, empty_state, page, page_head, tabs};
use crate::web::{Context, now};

const RANGES: [i64; 3] = [7, 30, 90];

/// `GET /admin/map`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    if !context.state.visits.is_on() {
        return crate::web::pages::admin_features::visits_off(&context);
    }
    let days = context
        .query
        .get("days")
        .and_then(|days| days.parse::<i64>().ok())
        .filter(|days| RANGES.contains(days))
        .unwrap_or(30);
    let countries = match context
        .state
        .visits
        .countries(&context.state.db, now(), days, None)
        .await
    {
        Ok(countries) => countries,
        Err(error) => return server_error(error),
    };
    let on_map: Vec<&(String, i64)> = countries
        .iter()
        .filter(|(code, _)| WORLD.has(code))
        .collect();
    let most = on_map
        .iter()
        .map(|(_, count)| u64::try_from(*count).unwrap_or(0))
        .max()
        .unwrap_or(0);
    let total: i64 = on_map.iter().map(|(_, count)| *count).sum();
    let points = globe_points(&countries);
    let ui = Ui::current();
    let links: Vec<(String, Text)> = RANGES
        .iter()
        .map(|range| {
            (
                crate::visits::map_link(*range),
                Text::VisitsRange { days: *range },
            )
        })
        .collect();
    let all: Vec<(&str, Text)> = links
        .iter()
        .map(|(link, text)| (link.as_str(), *text))
        .collect();
    let main = html! {
        (page_head(&ui, &ui.t(Text::MapTitle), PageHead::lead(ui.t(Text::MapLead)).see_also(Text::AdminVisitsLink, crate::web::pages::common::ADMIN_VISITS)))
        (tabs(&ui, Text::VisitsRangesLabel, &all, &crate::visits::map_link(days)))
        @if on_map.is_empty() {
            (empty_state(&ui, Text::MapNone, Text::VisitsNoneHow, None))
        } @else {
            p role="status" { (ui.t(Text::MapTotal { visitors: total, places: i64::try_from(on_map.len()).unwrap_or(0) })) }
            // Without a script the page is the flat map and the table, and
            // the buttons stay hidden. With one (and WebGL), map-globe.js
            // shows them and draws the globe in place of the flat map.
            nav.map-nav hidden data-map-switch aria-label=(ui.t(Text::MapShowLabel)) {
                button.button type="button" data-map-mode="globe" aria-pressed="true" { (ui.t(Text::MapShowGlobe)) }
                button.button type="button" data-map-mode="flat" aria-pressed="false" { (ui.t(Text::MapShowFlat)) }
            }
            div.map-stage data-map-stage data-countries=(globe_json(&points)) data-globe-label=(ui.t(Text::VisitorGlobeLabel)) {
                svg.visitor-map viewBox=(WORLD.view_box) role="img" aria-label=(ui.t(Text::VisitorMapLabel)) {
                    @for (code, outline) in &WORLD.shapes {
                        @match on_map.iter().find(|(found, _)| found == code) {
                            Some((_, count)) => path class=(format!("visitor-shade-{}", shade(u64::try_from(*count).unwrap_or(0), most))) d=(outline) {
                                title { (crate::boards::world_map::title(crate::visits::country::name(code).unwrap_or(code), u64::try_from(*count).unwrap_or(0))) }
                            },
                            None => path.visitor-shade-0 d=(outline) {},
                        }
                    }
                }
                // The theme's colours for the globe, read by the script.
                @for colour in ["page", "base", "marker", "glow"] {
                    span.map-swatch data-map-colour=(colour) aria-hidden="true" {}
                }
            }
            // The globe's data rides on the stage (data-countries): only codes and
            // numbers, never run as code, so the script rule is not touched.
            @if !points.is_empty() {
                script src=(crate::web::assets::MAP_GLOBE_SCRIPT_PATH) defer {}
            }
            (table_box("map-countries", html! {
                table.stack {
                    thead { tr {
                        th scope="col" { (ui.t(Text::MapColumnPlace)) }
                        th scope="col" { (ui.t(Text::VisitsColumnVisitors)) }
                    } }
                    tbody {
                        @for (code, count) in &on_map {
                            tr {
                                th scope="row" { (crate::visits::country::name(code).unwrap_or(code)) }
                                td.number data-label=(ui.t(Text::VisitsColumnVisitors)) {
                                    @if *count < GLOBE_LEAST_VISITS { (ui.t(Text::MapFewerThanFive)) } @else { (count) }
                                }
                            }
                        }
                    }
                }
            }))
        }
        p.hint { (ui.t(Text::MapGuess)) }
        p.hint { (ui.t(Text::MapOtherTypes)) }
    };
    page(&ui, Text::MapTitle, false, main)
}
