//! Admin → Map on a globe or a flat world (#517): what Jellyfin and Plex are
//! playing, and the cities that visits, sign-ins and attacks came from. This
//! page writes the list, with every word and place, and each city opens to
//! say what happened there; `static/streams.js` draws the map from it and
//! asks for the list again every few seconds. Nothing is kept until an admin
//! turns it on (see [`crate::streams`]).

use axum::response::{Html, IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::streams::events::{self, Kind};
use crate::streams::{self, KEEP_DAYS, Play, place_words};
use crate::web::pages::activity_tabs::{Part, strip};
use crate::web::pages::common::{
    ADMIN_MAP, ADMIN_MAP_HOME, ADMIN_MAP_PLAYING, ADMIN_MAP_STREAMS, answer, redirect, server_error,
};
use crate::web::request::Posted;
use crate::web::text::Text;
use crate::web::ui::{PageHead, Ui, empty_state, page, page_head, tabs, two_factor_gate};
use crate::web::{Context, assets, now};

const DAY: i64 = 86_400;
/// The most lines shown under one city.
const MOST_LINES: usize = events::MOST_PER_PLACE;

/// What the map shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Streams,
    Visitors,
    SignIns,
    Attacks,
}

impl Tab {
    /// What `?show=` says for it.
    pub fn show(self) -> &'static str {
        match self {
            Self::Streams => "streams",
            Self::Visitors => "visitors",
            Self::SignIns => "sign-ins",
            Self::Attacks => "attacks",
        }
    }

    pub fn from_show(show: &str) -> Option<Self> {
        [Self::Streams, Self::Visitors, Self::SignIns, Self::Attacks]
            .into_iter()
            .find(|tab| tab.show() == show)
    }

    /// The kept events it shows; streams have their own table.
    fn kinds(self) -> Option<[Kind; 2]> {
        match self {
            Self::Streams => None,
            Self::Visitors => Some([Kind::Visit, Kind::Visit]),
            Self::SignIns => Some([Kind::SignIn, Kind::Failed]),
            Self::Attacks => Some([Kind::Attack, Kind::Blocked]),
        }
    }

    /// The days that can be shown; 0 is what plays now.
    fn ranges(self) -> &'static [i64] {
        match self {
            Self::Streams => &[0, 1, 7, KEEP_DAYS],
            _ => &[1, 7, KEEP_DAYS],
        }
    }

    fn usual_days(self) -> i64 {
        match self {
            Self::Streams => 0,
            _ => KEEP_DAYS,
        }
    }
}

/// The address of `tab` for `days`, of everyone or one person.
pub fn link(tab: Tab, days: i64, who: Option<&str>) -> String {
    let map = ADMIN_MAP;
    let show = tab.show();
    let mut link = format!("{map}?show={show}&days={days}");
    if let Some(who) = who {
        link.push_str("&who=");
        link.push_str(&crate::web::form::percent_encode(who));
    }
    link
}

fn list_from(tab: Tab, days: i64, who: Option<&str>) -> String {
    let asked = link(tab, days, who);
    let query = asked.split_once('?').map_or("", |(_, query)| query);
    let list = ADMIN_MAP_PLAYING;
    format!("{list}?{query}")
}

/// What the address asks for.
struct Asked {
    tab: Tab,
    days: i64,
    /// A media server's user for streams, an account's number for sign-ins.
    who: Option<String>,
}

fn asked(context: &Context, tab: Tab) -> Asked {
    let days = context
        .query
        .get("days")
        .and_then(|days| days.parse::<i64>().ok())
        .filter(|days| tab.ranges().contains(days))
        .unwrap_or_else(|| tab.usual_days());
    let who = context
        .query
        .get("who")
        .filter(|who| !who.is_empty())
        .filter(|who| match tab {
            Tab::Streams => true,
            Tab::SignIns => who.parse::<i64>().is_ok(),
            Tab::Visitors | Tab::Attacks => false,
        })
        .map(|who| who.to_string());
    Asked { tab, days, who }
}

/// One line under a city.
struct Line {
    words: String,
    at: i64,
}

/// A city and what came from it.
struct City {
    country: String,
    region: Option<String>,
    city: Option<String>,
    /// Longitude, latitude.
    at: (f64, f64),
    times: i64,
    bad: i64,
    lines: Vec<Line>,
}

/// Everything the page and the list need, read at once.
struct Read {
    on: bool,
    sources: usize,
    home: Option<(f64, f64)>,
    playing: Vec<Play>,
    cities: Vec<City>,
    /// How often, how many of those failed or were blocked, from how many
    /// places.
    totals: (i64, i64, i64),
    /// Who can be chosen: what `who=` says, and their name.
    people: Vec<(String, String)>,
}

fn line_words(ui: &Ui, happening: &events::Happening) -> String {
    let what = happening.what.as_str();
    let mut words = match happening.kind {
        Kind::SignIn => ui
            .t(Text::MapLineSignedIn)
            .replacen(
                "{person}",
                happening.person.as_deref().unwrap_or_default(),
                1,
            )
            .replacen("{what}", what, 1),
        Kind::Failed => ui.t(Text::MapLineFailed).replacen("{what}", what, 1),
        Kind::Visit => ui.t(Text::MapLineVisit).replacen(
            "{what}",
            &crate::web::pages::admin_visits::place_name(ui, what),
            1,
        ),
        Kind::Blocked => ui.t(Text::MapLineBlocked).replacen("{what}", what, 1),
        Kind::Attack => ui.t(Text::MapLineAttack).replacen("{what}", what, 1),
    };
    if happening.times > 1 {
        words.extend([' ', '×', ' ']);
        words.push_str(&happening.times.to_string());
    }
    words
}

/// The earlier plays, city by city.
fn watched_cities(
    db: &rusqlite::Connection,
    since: i64,
    who: Option<&str>,
    ui: &Ui,
) -> rusqlite::Result<Vec<City>> {
    let mut cities: Vec<City> = streams::cities_since(db, since, who)?
        .into_iter()
        .map(|spot| City {
            country: spot.country,
            region: spot.region,
            city: spot.city,
            at: spot.at,
            times: spot.times,
            bad: 0,
            lines: Vec::new(),
        })
        .collect();
    for play in streams::watched_since(db, since, who)? {
        let Some(city) = cities.iter_mut().find(|city| {
            city.country == play.country && city.region == play.region && city.city == play.city
        }) else {
            continue;
        };
        if city.lines.len() < MOST_LINES {
            city.lines.push(Line {
                words: ui
                    .t(Text::MapLinePlay)
                    .replacen("{person}", &play.user, 1)
                    .replacen("{what}", &play.title, 1),
                at: play.at,
            });
        }
    }
    Ok(cities)
}

async fn read(context: &Context, asked: &Asked) -> Result<Read, crate::db::DbError> {
    let (tab, days, who) = (asked.tab, asked.days, asked.who.clone());
    let ui = Ui::current();
    context
        .state
        .db
        .read(move |db| {
            let at = now();
            let since = at - days * DAY;
            let mut found = Read {
                on: streams::is_on(db)?,
                sources: streams::sources(db)?.len(),
                home: streams::home(db)?,
                playing: Vec::new(),
                cities: Vec::new(),
                totals: (0, 0, 0),
                people: Vec::new(),
            };
            match tab.kinds() {
                None => {
                    let who = who.as_deref();
                    found.playing = streams::playing(db, at)?;
                    found
                        .playing
                        .retain(|play| who.is_none_or(|who| play.user == who));
                    if days > 0 {
                        found.cities = watched_cities(db, since, who, &ui)?;
                        found.totals.0 = streams::plays_since(db, since, who)?;
                    }
                    // Now: whoever played in the last day can be chosen.
                    found.people = streams::watchers_since(db, at - days.max(1) * DAY)?
                        .into_iter()
                        .map(|user| (user.clone(), user))
                        .collect();
                }
                Some(kinds) => {
                    let account = who.as_deref().and_then(|who| who.parse().ok());
                    found.totals = events::totals(db, kinds, since, account)?;
                    found.cities = events::places(db, kinds, since, account)?
                        .into_iter()
                        .map(|place| City {
                            lines: place
                                .latest
                                .iter()
                                .map(|happening| Line {
                                    words: line_words(&ui, happening),
                                    at: happening.at,
                                })
                                .collect(),
                            country: place.country,
                            region: place.region,
                            city: place.city,
                            at: place.at,
                            times: place.times,
                            bad: place.bad,
                        })
                        .collect();
                    if tab == Tab::SignIns {
                        found.people = events::people(db, since)?
                            .into_iter()
                            .map(|(id, name)| (id.to_string(), name))
                            .collect();
                    }
                }
            }
            Ok(found)
        })
        .await
}

fn state_word(state: &str) -> Text {
    match state {
        "paused" => Text::MapStatePaused,
        "buffering" => Text::MapStateBuffering,
        _ => Text::MapStatePlaying,
    }
}

fn count(number: usize) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

/// The line of counts that stays on screen.
fn counts(ui: &Ui, found: &Read, asked: &Asked) -> Markup {
    let (times, bad, places) = found.totals;
    let words = match asked.tab {
        Tab::Streams => {
            let away: std::collections::BTreeSet<String> = found
                .playing
                .iter()
                .filter_map(|play| {
                    let country = play.country.as_deref()?;
                    Some(place_words(
                        play.city.as_deref(),
                        play.region.as_deref(),
                        country,
                    ))
                })
                .collect();
            let mut words = ui
                .t(Text::MapStreamsCounts {
                    playing: count(found.playing.len()),
                    places: count(away.len()),
                })
                .into_owned();
            if asked.days > 0 {
                words.push(' ');
                words.push_str(&ui.t(Text::MapStreamsPlays {
                    plays: times,
                    days: asked.days,
                }));
            }
            words
        }
        Tab::Visitors => ui
            .t(Text::MapVisitsPlaces {
                visits: times,
                places,
            })
            .into_owned(),
        Tab::SignIns => ui
            .t(Text::MapSignInsPlaces {
                signed_in: times - bad,
                failed: bad,
                places,
            })
            .into_owned(),
        Tab::Attacks => ui.t(Text::MapAttacksPlaces { times, places }).into_owned(),
    };
    html! { p.stream-counts role="status" { (words) } }
}

fn city_summary(ui: &Ui, tab: Tab, city: &City) -> String {
    match tab {
        Tab::Streams => ui.t(Text::MapPlays { times: city.times }),
        Tab::Visitors => ui.t(Text::MapSpotVisits { times: city.times }),
        Tab::SignIns => ui.t(Text::MapSpotSignIns {
            signed_in: city.times - city.bad,
            failed: city.bad,
        }),
        Tab::Attacks => ui.t(Text::MapSpotAttacks { times: city.times }),
    }
    .into_owned()
}

/// The cities, each opening to say what happened there.
fn cities(ui: &Ui, found: &Read, tab: Tab) -> Markup {
    html! {
        h2 { (ui.t(Text::MapEarlier)) }
        @if found.cities.is_empty() {
            p.hint {
                @if tab == Tab::Streams { (ui.t(Text::MapNothingEarlier)) }
                @else { (ui.t(Text::MapNothingPlaced)) }
            }
        }
        ul {
            @for city in &found.cities {
                li.stream-spot data-spot data-lon=(city.at.0) data-lat=(city.at.1) data-times=(city.times)
                    data-bad[city.bad * 2 > city.times]
                    data-key=(format!("{}|{}|{}", city.country, city.region.as_deref().unwrap_or(""), city.city.as_deref().unwrap_or(""))) {
                    details {
                        summary {
                            span.stream-dot data-dot aria-hidden="true" {}
                            span data-card-line { (place_words(city.city.as_deref(), city.region.as_deref(), &city.country)) }
                            span.stream-state data-card-line { (city_summary(ui, tab, city)) }
                        }
                        ul {
                            @for line in &city.lines {
                                @let when = crate::web::clock::Moment::in_zone(line.at, &ui.time_zone);
                                li {
                                    span { (line.words) }
                                    time.stream-state datetime=(when.machine) { (when.shown) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The list: what plays now and, for a range of days, where from before.
fn list(ui: &Ui, found: &Read, asked: &Asked) -> Markup {
    let at_home = count(found.playing.iter().filter(|play| play.home).count());
    let home_words = if at_home > 0 {
        ui.t(Text::MapHomeCount { count: at_home })
    } else {
        ui.t(Text::MapHomeServer)
    };
    html! {
        div.stream-list data-list {
            @if let Some((latitude, longitude)) = found.home {
                span hidden data-home-words=(home_words) data-lat=(latitude) data-lon=(longitude) {}
            }
            (counts(ui, found, asked))
            @if asked.tab == Tab::Streams {
                h2 { (ui.t(Text::MapPlayingNow)) }
                @if found.playing.is_empty() {
                    p.hint { (ui.t(Text::MapNothingPlaying)) }
                }
                ul {
                    @for play in &found.playing {
                        @let place = match play.country.as_deref() {
                            Some(country) => place_words(play.city.as_deref(), play.region.as_deref(), country),
                            None if play.home => ui.t(Text::MapHomeNetwork).to_string(),
                            None => ui.t(Text::MapPlaceUnknown).to_string(),
                        };
                        li {
                            button.stream-row type="button" aria-pressed="false" data-play=(play.id) data-state=(play.state)
                                data-home[play.home] data-lon=[play.at.map(|at| at.0)] data-lat=[play.at.map(|at| at.1)] {
                                span.stream-dot data-dot aria-hidden="true" {}
                                b data-card-line { (play.user) }
                                span.stream-state { (ui.t(state_word(&play.state))) }
                                span.stream-more data-card-line { (play.title) }
                                span.stream-more data-card-line { (place) }
                                span.stream-more data-card-line { (play.device) }
                            }
                        }
                    }
                }
            }
            @if asked.days > 0 {
                (cities(ui, found, asked.tab))
            }
        }
    }
}

fn switch(ui: &Ui, on: bool) -> Markup {
    html! {
        form method="post" action=(ADMIN_MAP_STREAMS) {
            @if on {
                input type="hidden" name="on" value="0";
                button.button.button-secondary type="submit" { (ui.t(Text::MapStreamsTurnOff)) }
            } @else {
                input type="hidden" name="on" value="1";
                button.button type="submit" { (ui.t(Text::MapStreamsTurnOn)) }
            }
        }
    }
}

/// The map itself: two canvases, the zoom buttons and the key. The script
/// draws; without it only the list is shown.
fn stage(ui: &Ui, asked: &Asked) -> Markup {
    html! {
        div.stream-stage data-streams data-needs-script hidden
            data-from=(list_from(asked.tab, asked.days, asked.who.as_deref()))
            data-atlas=(assets::WORLD_ATLAS_PATH) data-states=(assets::STATES_PATH) {
            canvas data-base {}
            canvas data-arcs role="img" aria-label=(ui.t(Text::MapStreamsPicture)) {}
            div.stream-card data-card hidden {}
            div.stream-zoom {
                button.net-ib type="button" data-zoom="1.35" aria-label=(ui.t(Text::NetworkGraphZoomIn)) { "+" }
                button.net-ib type="button" data-zoom="0.74" aria-label=(ui.t(Text::NetworkGraphZoomOut)) { "\u{2212}" }
                button.net-ib type="button" data-zoom="0" aria-label=(ui.t(Text::MapWholeWorld)) { "\u{2922}" }
            }
            @match asked.tab {
                Tab::Streams => ul.stream-key {
                    li { i.stream-line.is-playing aria-hidden="true" {} (ui.t(Text::MapStatePlaying)) }
                    li { i.stream-line.is-buffering aria-hidden="true" {} (ui.t(Text::MapStateBuffering)) }
                    li { i.stream-line.is-paused aria-hidden="true" {} (ui.t(Text::MapStatePaused)) }
                    li { i.stream-line.is-ended aria-hidden="true" {} (ui.t(Text::MapStateEnded)) }
                },
                Tab::SignIns => ul.stream-key {
                    li { i.stream-line aria-hidden="true" {} (ui.t(Text::MapKeySignedIn)) }
                    li { i.stream-line.is-bad aria-hidden="true" {} (ui.t(Text::MapKeyFailed)) }
                },
                Tab::Visitors | Tab::Attacks => {},
            }
        }
    }
}

/// A row of tabs the script reads: they look like the page's other tabs in
/// every theme, and are hidden without it.
fn choices(ui: &Ui, label: Text, what: &str, all: &[(&str, Text)]) -> Markup {
    html! {
        nav.tabs.stream-choices aria-label=(ui.t(label)) data-needs-script hidden {
            ul {
                @for (value, words) in all {
                    li {
                        a href="#map" role="button" data-map-view=[(what == "view").then_some(value)]
                            data-map-look=[(what == "look").then_some(value)]
                            data-map-mark=[(what == "mark").then_some(value)] {
                            (ui.t(*words))
                        }
                    }
                }
            }
        }
    }
}

/// Choosing one person, for streams and sign-ins.
fn person_form(ui: &Ui, found: &Read, asked: &Asked) -> Markup {
    html! {
        form.row-tools method="get" action=(ADMIN_MAP) {
            input type="hidden" name="show" value=(asked.tab.show());
            input type="hidden" name="days" value=(asked.days);
            label for="map-who" { (ui.t(Text::MapPerson)) }
            select.text-input #map-who name="who" {
                option value="" { (ui.t(Text::ActivityEveryone)) }
                @for (value, name) in &found.people {
                    option value=(value) selected[asked.who.as_deref() == Some(value.as_str())] { (name) }
                }
            }
            button.button.button-secondary type="submit" { (ui.t(Text::VisitsBreakdownShow)) }
        }
    }
}

fn home_form(ui: &Ui, home: Option<(f64, f64)>) -> Markup {
    html! {
        details.stream-home open[home.is_none()] {
            summary { (ui.t(Text::MapHomeHeading)) }
            p.hint { (ui.t(Text::MapHomeHow)) }
            form.row-tools method="post" action=(ADMIN_MAP_HOME) data-home-form {
                label for="home-latitude" { (ui.t(Text::MapLatitude)) }
                input.text-input id="home-latitude" name="latitude" type="number" step="any" min="-90" max="90" required value=[home.map(|at| at.0)];
                label for="home-longitude" { (ui.t(Text::MapLongitude)) }
                input.text-input id="home-longitude" name="longitude" type="number" step="any" min="-180" max="180" required value=[home.map(|at| at.1)];
                button.button.button-secondary type="submit" { (ui.t(Text::MapHomeSave)) }
                button.button.button-secondary type="button" data-home-pick data-needs-script hidden { (ui.t(Text::MapHomePick)) }
            }
        }
    }
}

fn lead(tab: Tab) -> Text {
    match tab {
        Tab::Streams => Text::MapStreamsLead,
        Tab::Visitors => Text::MapVisitsCityLead,
        Tab::SignIns => Text::MapSignInsCityLead,
        Tab::Attacks => Text::MapAttacksLead,
    }
}

/// One tab of the map. `kinds` is the Map's own row of tabs.
pub async fn view(context: &Context, tab: Tab, kinds: impl Fn(&Ui) -> Markup) -> Response {
    let asked = asked(context, tab);
    let found = match read(context, &asked).await {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let links: Vec<(String, Text)> = tab
        .ranges()
        .iter()
        .map(|range| {
            let words = match *range {
                0 => Text::MapRangeNow,
                1 => Text::MapRangeDay,
                days => Text::VisitsRange { days },
            };
            (link(tab, *range, asked.who.as_deref()), words)
        })
        .collect();
    let ranges: Vec<(&str, Text)> = links
        .iter()
        .map(|(link, words)| (link.as_str(), *words))
        .collect();
    let can_place = crate::visits::city::path().exists();
    // Recording people's places, and saying where home is, take two steps.
    let can_change = matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)));
    // Visits and sign-ins also have totals by country, kept for longer.
    let by_country = match tab {
        Tab::Visitors => Some(crate::visits::map_link(30)),
        Tab::SignIns => Some(crate::visits::map_sign_ins_link(30, None, None)),
        Tab::Streams | Tab::Attacks => None,
    }
    .map(|link| format!("{link}&by=country"));
    let main = html! {
        (page_head(&ui, &ui.t(Text::MapTitle), PageHead::lead(ui.t(lead(tab)))))
        (strip(&ui, Part::Map))
        div.map-tools {
            (kinds(&ui))
            @if found.on {
                (tabs(&ui, Text::VisitsRangesLabel, &ranges, &link(tab, asked.days, asked.who.as_deref())))
                @if matches!(tab, Tab::Streams | Tab::SignIns) {
                    (person_form(&ui, &found, &asked))
                }
                (choices(&ui, Text::MapShape, "view", &[("globe", Text::MapGlobe), ("flat", Text::MapFlat)]))
                (choices(&ui, Text::MapMarks, "mark", &[("circles", Text::MapCircles), ("heat", Text::MapHeat)]))
                (choices(&ui, Text::MapLook, "look", &[
                    ("theme", Text::MapLookTheme),
                    ("ocean", Text::MapLookOcean),
                    ("wire", Text::MapLookWire),
                    ("dots", Text::MapLookDots),
                    ("night", Text::MapLookNight),
                ]))
            }
        }
        @if !can_place {
            p.notice role="status" { (ui.t(Text::MapNoCityList)) }
        }
        @if tab == Tab::Streams && found.sources == 0 {
            (empty_state(&ui, Text::MapStreamsNoSource, Text::MapStreamsNoSourceHow, None))
            p { a href=(crate::web::pages::common::ADMIN_CONNECTIONS) { (ui.t(Text::MapStreamsConnect)) } }
        }
        @if !found.on {
            (empty_state(&ui, Text::MapStreamsOff, Text::MapStreamsOffHow, None))
            @if can_change {
                (switch(&ui, false))
            } @else {
                (two_factor_gate(&ui, Text::MapStreamsLocked))
            }
        } @else {
            @if found.home.is_none() {
                p.hint { (ui.t(Text::MapHomeUnset)) }
            }
            div.stream-grid id="map" {
                (stage(&ui, &asked))
                (list(&ui, &found, &asked))
            }
            @if let Some(link) = &by_country {
                p { a href=(link) { (ui.t(Text::MapByCountry)) } }
            }
            p.hint { (ui.t(if tab == Tab::Streams { Text::MapStreamsGuess } else { Text::MapPlacesGuess })) }
            // The city list's licence asks for this link where its places are shown.
            p.hint { a href="https://db-ip.com" { (ui.t(Text::VisitsCountriesCreditLink)) } }
            @if can_change {
                (home_form(&ui, found.home))
                (switch(&ui, true))
            } @else {
                (two_factor_gate(&ui, Text::MapStreamsLocked))
            }
            @for script in assets::STREAMS_SCRIPTS {
                script src=(script) defer {}
            }
        }
    };
    page(&ui, Text::MapTitle, false, main)
}

/// `GET /admin/map/playing`: the list alone, for the script.
pub async fn playing(_who: AdminSession, context: Context) -> Response {
    let tab = context
        .query
        .get("show")
        .and_then(Tab::from_show)
        .unwrap_or(Tab::Streams);
    let asked = asked(&context, tab);
    match read(&context, &asked).await {
        Ok(found) if found.on => {
            Html(list(&Ui::current(), &found, &asked).into_string()).into_response()
        }
        Ok(_) => redirect(&link(tab, asked.days, None)),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}

/// `POST /admin/map/streams`: on, or off and forgotten.
pub async fn switch_on(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let on = answer(&answers, "on") == "1";
    let from = context.from;
    let done = context
        .state
        .db
        .call(move |db| {
            let tx = db.transaction()?;
            if streams::is_on(&tx)? != on {
                streams::set_on(&tx, on)?;
                let (before, after) = if on { ("off", "on") } else { ("on", "off") };
                record_admin_change(
                    &tx,
                    now(),
                    &who.as_admin(),
                    Event::SettingChanged,
                    streams::LOG_SUBJECT,
                    Some((before, after)),
                    from,
                )?;
            }
            tx.commit()
        })
        .await;
    match done {
        Ok(()) => redirect(&link(Tab::Streams, 0, None)),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}

/// `POST /admin/map/home`: where the lines start.
pub async fn save_home(_who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some((latitude, longitude)) =
        streams::place_of(answer(&answers, "latitude"), answer(&answers, "longitude"))
    else {
        return redirect(&link(Tab::Streams, 0, None));
    };
    let done = context
        .state
        .db
        .call(move |db| streams::set_home(db, latitude, longitude))
        .await;
    match done {
        Ok(()) => redirect(&link(Tab::Streams, 0, None)),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}
