//! Admin → Visitors (roadmap step 22, f17): private visitor counts. The
//! last 30 days, the top pages for 7, 30 or 90 days, and the promise in
//! plain words: what is counted, what isn't, no cookies, nothing personal.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::visits::series::{Filter, change_percent};
use crate::visits::{Facet, PLACE_BOTTLESHIP};
use crate::web::pages::admin::table_box;
use crate::web::pages::common::server_error;
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, notice, page, spaced};
use crate::web::{Context, now};

/// The ranges offered.
const RANGES: [i64; 3] = [7, 30, 90];

/// What the address asks for, and how to write a link that changes one part
/// of it and keeps the rest.
#[derive(Clone)]
struct View {
    days: i64,
    place: Option<String>,
    filter: Filter,
    /// Which list each panel shows: pages, sources, devices.
    pages: Facet,
    sources: Facet,
    devices: Facet,
    /// The one list shown in full (DETAILS).
    detail: Option<Facet>,
}

/// The Pages panel shows the most visited pages, or `Entry` pages.
const PAGE_TABS: [Option<Facet>; 2] = [None, Some(Facet::Entry)];
const SOURCE_TABS: [Facet; 3] = [Facet::Source, Facet::UtmSource, Facet::UtmCampaign];
const DEVICE_TABS: [Facet; 3] = [Facet::Browser, Facet::System, Facet::Device];

impl View {
    fn read(context: &Context) -> Self {
        let get = |name: &str| context.query.get(name).filter(|text| text.len() <= 300);
        let days = get("days")
            .and_then(|days| days.parse::<i64>().ok())
            .filter(|days| RANGES.contains(days))
            .unwrap_or(30);
        let place = get("place")
            .filter(|place| !place.is_empty())
            .map(str::to_string);
        let filter = match (get("fp"), get("fq"), get("ff"), get("fv")) {
            (Some(place), Some(path), _, _) if !place.is_empty() => Filter::Page {
                place: place.to_string(),
                path: path.to_string(),
            },
            (_, _, Some(facet), Some(value)) => Facet::from_key(facet)
                .filter(|_| !value.is_empty())
                .map_or(Filter::Nothing, |facet| Filter::Value {
                    facet,
                    value: value.to_string(),
                }),
            _ => Filter::Nothing,
        };
        let tab = |name: &str, allowed: &[Facet], start: Facet| {
            get(name)
                .and_then(Facet::from_key)
                .filter(|facet| allowed.contains(facet))
                .unwrap_or(start)
        };
        Self {
            days,
            place,
            filter,
            pages: tab("tp", &[Facet::Entry], Facet::Source),
            sources: tab("ts", &SOURCE_TABS, Facet::Source),
            devices: tab("td", &DEVICE_TABS, Facet::Browser),
            detail: get("detail").and_then(Facet::from_key),
        }
    }

    /// The page's address with this view.
    fn link(&self) -> String {
        let mut parts = vec![format!("days={}", self.days)];
        if let Some(place) = &self.place {
            parts.push(format!("place={}", crate::visits::series::encode(place)));
        }
        match &self.filter {
            Filter::Nothing => {}
            Filter::Page { place, path } => {
                parts.push(format!("fp={}", crate::visits::series::encode(place)));
                parts.push(format!("fq={}", crate::visits::series::encode(path)));
            }
            Filter::Value { facet, value } => {
                parts.push(format!("ff={}", facet.key()));
                parts.push(format!("fv={}", crate::visits::series::encode(value)));
            }
        }
        if self.pages == Facet::Entry {
            parts.push("tp=entry".to_string());
        }
        if self.sources != Facet::Source {
            parts.push(format!("ts={}", self.sources.key()));
        }
        if self.devices != Facet::Browser {
            parts.push(format!("td={}", self.devices.key()));
        }
        if let Some(facet) = self.detail {
            parts.push(format!("detail={}", facet.key()));
        }
        ["/admin/visits?", &parts.join("&")].concat()
    }

    fn with(&self, change: impl FnOnce(&mut Self)) -> String {
        let mut next = self.clone();
        change(&mut next);
        next.link()
    }
}

/// A change since the period before: a short mark and percent to see, the
/// whole sentence for a screen reader and as a tooltip; never colour alone.
fn change_line(ui: &Ui, now: i64, before: i64, days: i64) -> Markup {
    html! {
        @match change_percent(now, before) {
            None => span.visit-change { (ui.t(Text::VisitsNothingBefore)) },
            Some(0) => span.visit-change title=(ui.t(Text::VisitsSameAsBefore { days })) {
                (ui.t(Text::VisitsSameShort))
                span.visually-hidden { (' ') (ui.t(Text::VisitsSameAsBefore { days })) }
            },
            Some(pct) if pct > 0 => span.visit-change title=(ui.t(Text::VisitsUp { pct, days })) {
                (crate::visits::series::UP) (ui.t(Text::VisitsShort { pct }))
                span.visually-hidden { (ui.t(Text::VisitsUp { pct, days })) }
            },
            Some(pct) => span.visit-change title=(ui.t(Text::VisitsDown { pct: -pct, days })) {
                (crate::visits::series::DOWN) (ui.t(Text::VisitsShort { pct: -pct }))
                span.visually-hidden { (ui.t(Text::VisitsDown { pct: -pct, days })) }
            },
        }
    }
}

/// One number box.
fn number_box(ui: &Ui, label: Text, now: i64, before: i64, days: i64) -> Markup {
    html! {
        div.visit-box {
            dt { (ui.t(label)) }
            dd { span.visit-number { (now) } (change_line(ui, now, before, days)) }
        }
    }
}

/// A panel's list: each value a link that narrows the graph and numbers.
fn panel_rows(ui: &Ui, view: &View, facet: Facet, values: &[(String, i64)]) -> Markup {
    let most = values
        .iter()
        .map(|(_, visitors)| *visitors)
        .max()
        .unwrap_or(0);
    html! {
        @if values.is_empty() {
            p { (ui.t(Text::VisitsBreakdownNone)) }
        } @else {
            table.visit-list {
                thead { tr {
                    th scope="col" { (ui.t(facet_name(facet))) }
                    th scope="col" { (ui.t(Text::VisitsColumnVisitors)) }
                } }
                tbody {
                    @for (value, visitors) in values.iter().take(if view.detail.is_some() { usize::MAX } else { crate::visits::BREAKDOWN_TOP }) {
                        tr {
                            th scope="row" {
                                a.visit-filter href=(view.with(|next| {
                                    next.filter = Filter::Value { facet, value: value.clone() };
                                })) { (value_name(ui, facet, value)) }
                            }
                            td {
                                (visitors)
                                meter.table-meter value=(visitors) min="0" max=(most) aria-hidden="true" {}
                            }
                        }
                    }
                }
            }
            @if values.len() >= crate::visits::BREAKDOWN_TOP && view.detail.is_none() {
                p.visit-more { a href=(view.with(|next| next.detail = Some(facet))) { (ui.t(Text::VisitsDetailsLink)) } }
            }
        }
    }
}

/// One day's unique visitors: "fewer than 5" below five, the word
/// "partial" beside a partial day, "saved at midnight" for today.
fn unique_cell(ui: &Ui, count: Option<&crate::visits::unique::DayCount>, today: bool) -> Markup {
    use crate::visits::unique::{Shown, shown};
    html! {
        @match count {
            None if today => span.visit-unique-note { (ui.t(Text::VisitsUniqueToday)) },
            None => span.visit-unique-note { (ui.t(Text::VisitsUniqueNotCounted)) },
            Some(count) => {
                @match shown(count.visitors) {
                    Shown::FewerThanFive => span.visit-unique-note { (ui.t(Text::VisitsUniqueFewer)) },
                    Shown::About(visitors) => span.visit-unique-number { (visitors) },
                }
                @if count.partial {
                    (' ')
                    span.visit-unique-partial { (ui.t(Text::VisitsUniquePartial)) }
                }
            }
        }
    }
}

/// A panel with a heading and links to switch what it lists.
fn panel(ui: &Ui, id: &str, heading: Text, tabs: Markup, body: Markup) -> Markup {
    html! {
        section.visit-panel aria-labelledby=(id) {
            h3 id=(id) { (ui.t(heading)) }
            (tabs)
            (body)
        }
    }
}

fn tab_links(ui: &Ui, label: Text, items: Vec<(String, Text, bool)>) -> Markup {
    html! {
        nav.visit-tabs aria-label=(ui.t(label)) {
            @for (href, text, current) in items {
                a href=(href) aria-current=[current.then_some("true")] { (ui.t(text)) }
                (' ')
            }
        }
    }
}

/// `GET /admin/visits`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    if !context.state.visits.is_on() {
        return crate::web::pages::admin_features::visits_off(
            &context,
            crate::web::pages::activity_tabs::Part::Visitors,
        );
    }
    let view = View::read(&context);
    let days = view.days;
    let report = match context
        .state
        .visits
        .report(&context.state.db, now(), days)
        .await
    {
        Ok(report) => report,
        Err(error) => return server_error(error),
    };
    let chosen = view.place.clone();
    let breakdown = match context
        .state
        .visits
        .breakdown(
            &context.state.db,
            now(),
            days,
            chosen.clone(),
            if view.detail.is_some() {
                crate::visits::BREAKDOWN_DETAILS
            } else {
                crate::visits::BREAKDOWN_TOP
            },
        )
        .await
    {
        Ok(breakdown) => breakdown,
        Err(error) => return server_error(error),
    };
    let series = match context
        .state
        .visits
        .series(
            &context.state.db,
            now(),
            days,
            chosen.clone(),
            view.filter.clone(),
        )
        .await
    {
        Ok(series) => series,
        Err(error) => return server_error(error),
    };
    let (steps_first, steps_last) = (
        series
            .points
            .first()
            .map(|point| point.day.clone())
            .unwrap_or_default(),
        series
            .points
            .last()
            .map(|point| point.day.clone())
            .unwrap_or_default(),
    );
    let (counted_links, counted_funnels) = match context
        .state
        .db
        .read(move |db| super::visit_funnels::load(db, &steps_first, &steps_last))
        .await
    {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let knows_countries = context.state.visits.knows_countries();
    let ui = Ui::current();
    let counted = report.days.iter().any(|day| day.totals.views > 0);
    let total = series.total();
    let graphed: Vec<(String, i64)> = series
        .points
        .iter()
        .map(|point| (point.day.clone(), series.graphed(point)))
        .collect();
    let most = graphed
        .iter()
        .map(|(_, count)| *count)
        .max()
        .unwrap_or(0)
        .max(1);
    let values = |facet: Facet| -> Vec<(String, i64)> {
        breakdown
            .facets
            .iter()
            .find(|(found, _)| *found == facet)
            .map(|(_, values)| values.clone())
            .unwrap_or_default()
    };
    // Unique visitors are one number a day for the whole site, so they show
    // only while no place or page is chosen.
    let whole_site = chosen.is_none() && view.filter == Filter::Nothing;
    let today = report.unique.first().map(|(day, _)| day.clone());
    let unique: std::collections::HashMap<&str, &crate::visits::unique::DayCount> = report
        .unique
        .iter()
        .filter_map(|(day, count)| count.as_ref().map(|count| (day.as_str(), count)))
        .collect();
    let graph_title = if series.has_views {
        Text::VisitsGraphViews
    } else {
        Text::VisitsGraphVisitors
    };
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::VisitsTitle), crate::web::ui::PageHead::lead(ui.t(Text::VisitsIntro))))
        (crate::web::pages::activity_tabs::strip(&ui, crate::web::pages::activity_tabs::Part::Visitors))
        @if report.full {
            (notice(&ui, NoticeKind::Important, Text::VisitsFullNotice))
        }

        // The range, and one place or all (#460).
        @let links: Vec<(String, Text)> = RANGES.iter().map(|range| (view.with(|next| next.days = *range), Text::VisitsRange { days: *range })).collect();
        @let tabs: Vec<(&str, Text)> = links.iter().map(|(link, text)| (link.as_str(), *text)).collect();
        div.visit-bar {
        (crate::web::ui::tabs(&ui, Text::VisitsRangesLabel, &tabs, &view.link()))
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
        }

        // Before the first visit, one box instead of rows of zeros (#201).
        @if !counted {
            (crate::web::ui::empty_state(&ui, Text::VisitsNone, Text::VisitsNoneHow, None))
        } @else {
            @if view.filter != Filter::Nothing {
                p.visit-filtering role="status" {
                    (ui.t(Text::VisitsFilterShowing))
                    (' ')
                    strong { (filter_name(&ui, &view.filter)) }
                    (' ')
                    a href=(view.with(|next| next.filter = Filter::Nothing)) { (ui.t(Text::VisitsFilterRemove)) }
                }
                p.hint { (ui.t(Text::VisitsFilterHint)) }
            }
            dl.visit-boxes {
                @if series.has_views {
                    (number_box(&ui, Text::VisitsColumnViews, total.views, series.before.views, days))
                }
                (number_box(&ui, Text::VisitsColumnVisitors, total.visitors, series.before.visitors, days))
                @if series.has_split {
                    (number_box(&ui, Text::VisitsColumnSignedIn, total.signed_in, series.before.signed_in, days))
                    (number_box(&ui, Text::VisitsColumnOthers, total.others, series.before.others, days))
                }
                div.visit-box {
                    dt { (ui.t(Text::VisitsBusiestDay)) }
                    dd {
                        @if let Some((day, count)) = series.busiest() {
                            span.visit-number { (count) }
                            span.visit-change { (day) }
                        } @else {
                            span.visit-change { (ui.t(Text::VisitsNone)) }
                        }
                    }
                }
            }
            h2 #visits-graph { (ui.t(graph_title)) }
            (crate::web::visits_graph::bars(&graphed, &spaced(&ui.t(graph_title), &ui.t(Text::VisitsRange { days }))))
            details.visit-table {
                summary { (ui.t(Text::VisitsTableSummary)) }
                (table_box("visits-graph", html! {
                    table {
                        thead {
                            tr {
                                th scope="col" { (ui.t(Text::VisitsColumnDay)) }
                                @if series.has_views { th scope="col" { (ui.t(Text::VisitsColumnViews)) } }
                                th scope="col" { (ui.t(Text::VisitsColumnVisitors)) }
                                @if series.has_split {
                                    th scope="col" { (ui.t(Text::VisitsColumnSignedIn)) }
                                    th scope="col" { (ui.t(Text::VisitsColumnOthers)) }
                                }
                                @if whole_site { th scope="col" { (ui.t(Text::VisitsUniqueHeading)) } }
                                th scope="col" { span.visually-hidden { (ui.t(Text::VisitsColumnBar)) } }
                            }
                        }
                        tbody {
                            @for point in series.points.iter().rev() {
                                tr {
                                    th.date scope="row" { (point.day) }
                                    @if series.has_views { td { (point.views) } }
                                    td { (point.visitors) }
                                    @if series.has_split {
                                        td { (point.signed_in) }
                                        td { (point.others) }
                                    }
                                    @if whole_site {
                                        td.visit-unique { (unique_cell(&ui, unique.get(point.day.as_str()).copied(), today.as_deref() == Some(point.day.as_str()))) }
                                    }
                                    td {
                                        meter.day-bar min="0" max=(most) value=(series.graphed(point)) {
                                            (series.graphed(point))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }))
                @if whole_site { p.hint { (ui.t(Text::VisitsUniqueAbout)) } }
            }
        }

        h2 #visits-from { (ui.t(Text::VisitsBreakdownHeading)) }
        p { (ui.t(Text::VisitsBreakdownIntro)) }
        p.hint { (ui.t(Text::VisitsClickHint)) }
        @if let Some(facet) = view.detail {
            h3 { (ui.t(facet_name(facet))) }
            p { a href=(view.with(|next| next.detail = None)) { (ui.t(Text::VisitsDetailsBack)) } }
            (panel_rows(&ui, &view, facet, &values(facet)))
        } @else if breakdown.facets.is_empty() && report.top.is_empty() {
            p { (ui.t(Text::VisitsBreakdownNone)) }
        } @else {
            div.visit-panels {
                // Pages: the most visited, or where visitors came in.
                @let page_tabs = PAGE_TABS.iter().map(|tab| match tab {
                    None => (view.with(|next| next.pages = Facet::Source), Text::VisitsTopHeading, view.pages != Facet::Entry),
                    Some(facet) => (view.with(|next| next.pages = *facet), facet_name(*facet), view.pages == Facet::Entry),
                }).collect::<Vec<_>>();
                (panel(&ui, "visits-pages", Text::VisitsPanelPages,
                    tab_links(&ui, Text::VisitsPanelPages, page_tabs),
                    html! {
                        @if view.pages == Facet::Entry {
                            (panel_rows(&ui, &view, Facet::Entry, &values(Facet::Entry)))
                        } @else {
                            @let shown: Vec<&crate::visits::TopPage> = report.top.iter().filter(|row| chosen.as_deref().is_none_or(|place| row.place == place)).collect();
                            @if shown.is_empty() {
                                p { (ui.t(Text::VisitsBreakdownNone)) }
                            } @else {
                                table.visit-list {
                                    thead { tr {
                                        th scope="col" { (ui.t(Text::VisitsColumnPage)) }
                                        th scope="col" { (ui.t(Text::VisitsColumnViews)) }
                                    } }
                                    tbody {
                                        @for row in shown {
                                            tr {
                                                th scope="row" {
                                                    a.visit-filter href=(view.with(|next| {
                                                        next.filter = Filter::Page { place: row.place.clone(), path: row.path.clone() };
                                                    })) { (if chosen.is_some() || breakdown.places.len() < 2 { row.path.clone() } else { spaced(&place_name(&ui, &row.place), &row.path).to_string() }) }
                                                }
                                                td { (row.totals.views) }
                                            }
                                        }
                                    }
                                }
                                p.hint { (ui.t(Text::VisitsTopHint)) }
                            }
                        }
                    }))
                (panel(&ui, "visits-sources", Text::VisitsPanelSources,
                    tab_links(&ui, Text::VisitsPanelSources, SOURCE_TABS.iter().map(|facet| (view.with(|next| next.sources = *facet), facet_name(*facet), view.sources == *facet)).collect()),
                    panel_rows(&ui, &view, view.sources, &values(view.sources))))
                (panel(&ui, "visits-locations", Text::VisitsPanelLocations,
                    html! {},
                    html! {
                        (panel_rows(&ui, &view, Facet::Country, &values(Facet::Country)))
                        p.hint {
                            @if knows_countries {
                                (ui.t(Text::VisitsCountriesCredit))
                                br;
                                a href="https://db-ip.com" { (ui.t(Text::VisitsCountriesCreditLink)) }
                            } @else {
                                (ui.t(Text::VisitsCountriesMissing))
                            }
                        }
                    }))
                (panel(&ui, "visits-devices", Text::VisitsPanelDevices,
                    tab_links(&ui, Text::VisitsPanelDevices, DEVICE_TABS.iter().map(|facet| (view.with(|next| next.devices = *facet), facet_name(*facet), view.devices == *facet)).collect()),
                    panel_rows(&ui, &view, view.devices, &values(view.devices))))
            }
        }

        (super::visit_funnels::section(&ui, context.query.get("funnel_notice"), &counted_links, &counted_funnels))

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

/// What a filter narrows to, in words.
fn filter_name(ui: &Ui, filter: &Filter) -> String {
    match filter {
        Filter::Nothing => String::new(),
        Filter::Page { place, path } => spaced(&place_name(ui, place), path).to_string(),
        Filter::Value { facet, value } => crate::visits::series::labelled(
            &ui.t(facet_name(*facet)),
            &value_name(ui, *facet, value),
        ),
    }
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
pub(crate) fn place_name(ui: &Ui, place: &str) -> String {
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
