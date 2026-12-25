//! Admin → Map: where visitors come from, by country. Counts come from the
//! Visitors page's own totals (no new data kept); the picture is the
//! shipped world map, drawn by the server (`web/country_map.rs`), with every
//! number also in a table. A flat map, so both sides of the world show at
//! once (it was a globe before). `static/map.js` adds zoom and
//! dragging; the page works the same without it.
//! `?show=sign-ins` draws the kept sign-ins instead (#517): by person if
//! chosen, and a country opens closer with the list of who signed in there.
//! While the Map keeps places, visitors, sign-ins and attacks are shown on
//! the globe by city instead (`map_streams`), and these country views are
//! behind `by=country`.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::boards::world_map::{FINE_WORLD, LEAST_VISITS};
use crate::web::country_map::{Mark, bar, drawn};
use crate::web::pages::admin::table_box;
use crate::web::pages::common::server_error;
use crate::web::pages::map_streams::{self, Tab};
use crate::web::text::Text;
use crate::web::ui::{PageHead, Ui, empty_state, page, page_head, tabs};
use crate::web::{Context, now};

const RANGES: [i64; 3] = [7, 30, 90];
const DAY: i64 = 86_400;
/// What `?show=` says for sign-ins.
const SIGN_INS: &str = "sign-ins";

/// The Map's row of tabs; visitors and sign-ins for the same days.
fn kinds(ui: &Ui, days: i64, shown: Tab) -> Markup {
    let streams = map_streams::link(Tab::Streams, 0, None);
    let visitors = crate::visits::map_link(days);
    let people = crate::visits::map_sign_ins_link(days, None, None);
    let attacks = map_streams::link(Tab::Attacks, 30, None);
    let current = match shown {
        Tab::Streams => &streams,
        Tab::Visitors => &visitors,
        Tab::SignIns => &people,
        Tab::Attacks => &attacks,
    };
    tabs(
        ui,
        Text::MapKinds,
        &[
            (&streams, Text::MapKindStreams),
            (&visitors, Text::MapKindVisitors),
            (&people, Text::MapKindSignIns),
            (&attacks, Text::MapKindAttacks),
        ],
        current,
    )
}

/// A link of the country views: while cities are kept it has to say so, or
/// it would open the globe.
fn country_link(link: String, cities_kept: bool) -> String {
    if cities_kept {
        format!("{link}&by=country")
    } else {
        link
    }
}

/// The map in its frame. The buttons need the script, so they start hidden.
fn stage(ui: &Ui, map: Markup) -> Markup {
    html! {
        div.map-stage data-map {
            (map)
            div.map-zoom hidden {
                button.net-ib type="button" data-map-zoom="in" aria-label=(ui.t(Text::NetworkGraphZoomIn)) { "+" }
                button.net-ib type="button" data-map-zoom="out" aria-label=(ui.t(Text::NetworkGraphZoomOut)) { "\u{2212}" }
                button.net-ib type="button" data-map-zoom="whole" aria-label=(ui.t(Text::MapWholeWorld)) { "\u{2922}" }
            }
        }
        script src=(crate::web::assets::MAP_SCRIPT_PATH) defer {}
    }
}

/// The sign-ins side: kept with or without visit counts, so it has its own
/// page even when those are off.
async fn sign_ins(context: &Context, days: i64, cities_kept: bool) -> Response {
    let person: Option<i64> = context.query.get("person").and_then(|id| id.parse().ok());
    // Only a country the map knows: it ends up in links and the query.
    let country: Option<&'static str> = context.query.get("country").and_then(|code| {
        FINE_WORLD
            .shapes
            .iter()
            .map(|(known, _)| *known)
            .find(|known| *known == code)
    });
    let since = now() - days * DAY;
    let found = context
        .state
        .db
        .read(move |db| crate::privacy::places::on_map(db, since, person, country))
        .await;
    let found = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let count = |times: i64| u64::try_from(times).unwrap_or(0);
    let most = found
        .countries
        .iter()
        .map(|(_, times)| count(*times))
        .max()
        .unwrap_or(0);
    let total: i64 = found.countries.iter().map(|(_, times)| *times).sum();
    let ranges: Vec<(String, Text)> = RANGES
        .iter()
        .map(|range| {
            (
                country_link(
                    crate::visits::map_sign_ins_link(*range, person, country),
                    cities_kept,
                ),
                Text::VisitsRange { days: *range },
            )
        })
        .collect();
    let ranges: Vec<(&str, Text)> = ranges
        .iter()
        .map(|(link, text)| (link.as_str(), *text))
        .collect();
    let named = |code: &str| {
        crate::visits::country::name(code)
            .unwrap_or(code)
            .to_string()
    };
    let open = |code: &str| crate::visits::map_sign_ins_link(days, person, Some(code));
    let marks: Vec<Mark<'_>> = found
        .countries
        .iter()
        .map(|(code, times)| Mark {
            code,
            count: count(*times),
            said: crate::boards::world_map::title(&named(code), count(*times)),
            link: Some(open(code)),
        })
        .collect();
    let main = html! {
        (page_head(&ui, &ui.t(Text::MapTitle), PageHead::lead(ui.t(Text::MapSignInsLead))))
        (crate::web::pages::activity_tabs::strip(&ui, crate::web::pages::activity_tabs::Part::Map))
        div.map-tools {
            (kinds(&ui, days, Tab::SignIns))
            (tabs(&ui, Text::VisitsRangesLabel, &ranges, &country_link(crate::visits::map_sign_ins_link(days, person, country), cities_kept)))
            form.row-tools method="get" action=(crate::web::pages::common::ADMIN_MAP) {
                input type="hidden" name="show" value=(SIGN_INS);
                input type="hidden" name="by" value="country";
                input type="hidden" name="days" value=(days);
                @if let Some(code) = country { input type="hidden" name="country" value=(code); }
                label for="map-person" { (ui.t(Text::MapPerson)) }
                select.text-input #map-person name="person" {
                    option value="" { (ui.t(Text::ActivityEveryone)) }
                    @for (id, name) in &found.people {
                        option value=(id) selected[person == Some(*id)] { (name) }
                    }
                }
                button.button.button-secondary type="submit" { (ui.t(Text::VisitsBreakdownShow)) }
            }
        }
        @if found.countries.is_empty() {
            (empty_state(&ui, Text::MapSignInsNone, Text::MapSignInsNoneHow, None))
        } @else {
            p role="status" { (ui.t(Text::MapSignInsTotal { sign_ins: total, places: i64::try_from(found.countries.len()).unwrap_or(0) })) }
            @if country.is_some() {
                p { a href=(country_link(crate::visits::map_sign_ins_link(days, person, None), cities_kept)) { (ui.t(Text::MapWholeWorld)) } }
            } @else {
                p.hint { (ui.t(Text::MapOpenCountry)) }
            }
            div.map-split {
                div.map-main {
                    // Decorative for a keyboard or screen reader: the table has the
                    // same countries as links.
                    (stage(&ui, drawn(&marks, country, None)))
                    @if let Some(code) = country {
                        h2 id="map-sign-ins" { (ui.t(Text::MapChosenIn).replacen("{country}", &named(code), 1)) }
                        @if found.shown.is_empty() {
                            p { (ui.t(Text::MapSignInsNone)) }
                        } @else {
                            (table_box("map-sign-ins", html! {
                                table.stack {
                                    thead { tr {
                                        th scope="col" { (ui.t(Text::MapPerson)) }
                                        th scope="col" { (ui.t(Text::PlacesWhen)) }
                                        th scope="col" { (ui.t(Text::PlacesApp)) }
                                    } }
                                    tbody {
                                        @for row in &found.shown {
                                            @let when = crate::web::clock::Moment::in_zone(row.at, &ui.time_zone);
                                            tr {
                                                th scope="row" { a href=(crate::visits::person_places_link(row.account)) { (row.person) } }
                                                td data-label=(ui.t(Text::PlacesWhen)) { time datetime=(when.machine) { (when.shown) } }
                                                td data-label=(ui.t(Text::PlacesApp)) {
                                                    @if let Some(app) = &row.app { (app) } @else { span.hint { (ui.t(Text::PlacesBlanked)) } }
                                                }
                                            }
                                        }
                                    }
                                }
                            }))
                        }
                    }
                }
                div.map-list {
                    h2.visually-hidden id="map-countries" { (ui.t(Text::MapCountries)) }
                    (table_box("map-countries", html! {
                        table.stack {
                            thead { tr {
                                th scope="col" { (ui.t(Text::MapColumnPlace)) }
                                th.number scope="col" { (ui.t(Text::MapKindSignIns)) }
                            } }
                            tbody {
                                @for (code, times) in &found.countries {
                                    tr {
                                        th scope="row" { a href=(open(code)) aria-current=[(country == Some(code.as_str())).then_some("true")] { (named(code)) } (bar(count(*times), most)) }
                                        td.number data-label=(ui.t(Text::MapKindSignIns)) { (times) }
                                    }
                                }
                            }
                        }
                    }))
                }
            }
        }
        @if !cities_kept {
            p.hint { a href=(map_streams::link(Tab::Streams, 0, None)) { (ui.t(Text::MapCitiesOffHint)) } }
        }
        p.hint { (ui.t(Text::MapSignInsGuess)) }
        p.hint { (ui.t(Text::MapOtherTypes)) }
    };
    page(&ui, Text::MapTitle, false, main)
}

/// Whether places are being kept, so the globe has cities to show.
async fn places_kept(context: &Context) -> bool {
    context
        .state
        .db
        .read(crate::streams::is_on)
        .await
        .unwrap_or(false)
}

/// `GET /admin/map`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let days = context
        .query
        .get("days")
        .and_then(|days| days.parse::<i64>().ok())
        .filter(|days| RANGES.contains(days))
        .unwrap_or(30);
    let kept = places_kept(&context).await;
    let asked = context.query.get("show").and_then(Tab::from_show);
    // Opened with nothing asked: streams while places are kept.
    let tab = asked.unwrap_or(if kept && context.query.get("days").is_none() {
        Tab::Streams
    } else {
        Tab::Visitors
    });
    // A person or a country only means something in the country view, as
    // do ranges longer than a city is kept.
    let by_country = context.query.get("by").is_some_and(|by| by == "country")
        || context.query.get("person").is_some()
        || context.query.get("country").is_some()
        || days > crate::streams::KEEP_DAYS;
    match tab {
        Tab::Streams | Tab::Attacks => {
            return map_streams::view(&context, tab, |ui| kinds(ui, 30, tab)).await;
        }
        Tab::SignIns if kept && !by_country => {
            return map_streams::view(&context, tab, |ui| kinds(ui, 30, tab)).await;
        }
        Tab::SignIns => return sign_ins(&context, days, kept).await,
        Tab::Visitors => {}
    }
    if !context.state.visits.is_on() {
        return crate::web::pages::admin_features::visits_off_with(
            &context,
            crate::web::pages::activity_tabs::Part::Map,
            html! { div.map-tools { (kinds(&Ui::current(), days, Tab::Visitors)) } },
        );
    }
    if kept && !by_country {
        return map_streams::view(&context, tab, |ui| kinds(ui, 30, tab)).await;
    }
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
        .filter(|(code, _)| FINE_WORLD.has(code))
        .collect();
    let most = on_map
        .iter()
        .map(|(_, count)| u64::try_from(*count).unwrap_or(0))
        .max()
        .unwrap_or(0);
    let total: i64 = on_map.iter().map(|(_, count)| *count).sum();
    let ui = Ui::current();
    let least = u64::try_from(LEAST_VISITS).unwrap_or(0);
    let marks: Vec<Mark<'_>> = on_map
        .iter()
        .map(|(code, visitors)| {
            let name = crate::visits::country::name(code).unwrap_or(code);
            let count = u64::try_from(*visitors).unwrap_or(0);
            Mark {
                code,
                // As the list: a few visitors look the same as five.
                count: count.max(least),
                said: if *visitors < LEAST_VISITS {
                    crate::boards::world_map::title_in_words(name, &ui.t(Text::MapFewerThanFive))
                } else {
                    crate::boards::world_map::title(name, count)
                },
                link: None,
            }
        })
        .collect();
    let links: Vec<(String, Text)> = RANGES
        .iter()
        .map(|range| {
            (
                country_link(crate::visits::map_link(*range), kept),
                Text::VisitsRange { days: *range },
            )
        })
        .collect();
    let all: Vec<(&str, Text)> = links
        .iter()
        .map(|(link, text)| (link.as_str(), *text))
        .collect();
    let main = html! {
        (page_head(&ui, &ui.t(Text::MapTitle), PageHead::lead(ui.t(Text::MapLead))))
        (crate::web::pages::activity_tabs::strip(&ui, crate::web::pages::activity_tabs::Part::Map))
        div.map-tools {
            (kinds(&ui, days, Tab::Visitors))
            (tabs(&ui, Text::VisitsRangesLabel, &all, &country_link(crate::visits::map_link(days), kept)))
        }
        @if on_map.is_empty() {
            (empty_state(&ui, Text::MapNone, Text::VisitsNoneHow, None))
        } @else {
            p role="status" { (ui.t(Text::MapTotal { visitors: total, places: i64::try_from(on_map.len()).unwrap_or(0) })) }
            div.map-split {
                div.map-main { (stage(&ui, drawn(&marks, None, Some(&ui.t(Text::VisitorMapLabel))))) }
                div.map-list {
                    h2.visually-hidden id="map-countries" { (ui.t(Text::MapCountries)) }
                    (table_box("map-countries", html! {
                        table.stack {
                            thead { tr {
                                th scope="col" { (ui.t(Text::MapColumnPlace)) }
                                th.number scope="col" { (ui.t(Text::VisitsColumnVisitors)) }
                            } }
                            tbody {
                                @for (code, count) in &on_map {
                                    tr {
                                        th scope="row" { (crate::visits::country::name(code).unwrap_or(code)) (bar(u64::try_from((*count).max(LEAST_VISITS)).unwrap_or(0), most)) }
                                        td.number data-label=(ui.t(Text::VisitsColumnVisitors)) {
                                            @if *count < LEAST_VISITS { (ui.t(Text::MapFewerThanFive)) } @else { (count) }
                                        }
                                    }
                                }
                            }
                        }
                    }))
                }
            }
        }
        @if !kept {
            p.hint { a href=(map_streams::link(Tab::Streams, 0, None)) { (ui.t(Text::MapCitiesOffHint)) } }
        }
        p.hint { (ui.t(Text::MapGuess)) }
        p.hint { (ui.t(Text::MapOtherTypes)) }
    };
    page(&ui, Text::MapTitle, false, main)
}
