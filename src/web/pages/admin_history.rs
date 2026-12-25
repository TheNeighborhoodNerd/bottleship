//! A widget tile's numbers over time (step 49b, f135): for each number its
//! last 24 hours and its last 90 days, drawn on the server as SVG like
//! Ghostship's graphs (no JavaScript). Admins only, and read through
//! [`crate::dashboards::Dashboards::tile_history`], which checks the tile.

use axum::response::Response;
use maud::{Markup, html};

use crate::access::Viewer;
use crate::auth::{AdminSession, Event, record_admin_change};
use crate::dashboards::TileId;
use crate::events::EventKind;
use crate::history::NumberHistory;
use crate::history::rules::{self, Direction, NewRule, Refused, text as rule_text};
use crate::history::words::{
    BACK, DAY_HEADING, DAYS_HEADING, EMPTY, FULL, INTRO, NOT_ENOUGH, number_name, span, summary,
    title_for,
};
use crate::machines::words::{graph_box, polyline};
use crate::web::clock::Moment;
use crate::web::pages::common::{
    ADMIN_ALERTS_PAGE, ADMIN_DASHBOARD, ADMIN_DASHBOARDS, ADMIN_TILE_HISTORY, ADMIN_TILE_RULE_ADD,
    ADMIN_TILE_RULE_DELETE, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::hidden_field;
use crate::web::ui::{Ui, page_titled};
use crate::web::{Context, Posted, now};

/// A graph of `points` from `low` to `high`, with when it starts and ends
/// (`dates` writes a moment), or a short note when there are fewer than
/// two.
pub fn graph(
    title: &str,
    points: &[(i64, f64)],
    (low, high): (f64, f64),
    dates: fn(i64) -> String,
) -> Markup {
    match (points.first(), points.last(), polyline(points, low, high)) {
        (Some(first), Some(last), Some(line)) if points.len() > 1 => {
            let words = summary(title, last.1, low, high);
            html! {
                figure.machine-graph-figure {
                    svg.machine-graph viewBox=(graph_box()) preserveAspectRatio="none" role="img" aria-label=(words) {
                        polyline points=(line) {}
                    }
                    figcaption {
                        (words)
                        br;
                        small { (span(&dates(first.0), &dates(last.0))) }
                    }
                }
            }
        }
        _ => html! { p { (NOT_ENOUGH) } },
    }
}

fn low_high(lows: impl Iterator<Item = f64>, highs: impl Iterator<Item = f64>) -> (f64, f64) {
    let low = lows.fold(f64::INFINITY, f64::min);
    let high = highs.fold(f64::NEG_INFINITY, f64::max);
    if low.is_finite() && high.is_finite() {
        (low, high)
    } else {
        (0.0, 0.0)
    }
}

fn moment(at: i64) -> String {
    Moment::from_epoch(at).shown
}

fn date(at: i64) -> String {
    crate::web::clock::day(at, &jiff::tz::TimeZone::UTC)
}

/// One number's two graphs. The 90 days are drawn by their daily averages,
/// scaled by the days' own lowest and highest readings.
pub fn number(found: &NumberHistory) -> Markup {
    let title = number_name(found.series.read, &found.series.name);
    let values = || found.day.iter().map(|(_, value)| *value);
    let day_range = low_high(values(), values());
    let averages: Vec<(i64, f64)> = found.days.iter().map(|d| (d.day, d.average)).collect();
    let days_range = low_high(
        found.days.iter().map(|d| d.low),
        found.days.iter().map(|d| d.high),
    );
    html! {
        section {
            h2 { (title) }
            h3 { (DAY_HEADING) }
            (graph(&title, &found.day, day_range, moment))
            h3 { (DAYS_HEADING) }
            (graph(&title, &averages, days_range, date))
        }
    }
}

/// `GET /admin/dashboard/tile/history?id=N`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let Some(tile) = context
        .query
        .get("id")
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return redirect(ADMIN_DASHBOARDS);
    };
    // Admins see every tile; the check is still made where it's read.
    let found = context
        .state
        .dashboards()
        .tile_history(&Viewer::Admin, true, TileId::new(tile), now())
        .await;
    let history = match found {
        Err(error) => return server_error(error),
        Ok(None) => return redirect("/admin/dashboards?notice=gone"),
        Ok(Some(history)) => history,
    };
    // Whether any place gets number alerts (else a rule's alerts go nowhere).
    let heard = context
        .state
        .db
        .read(crate::alerts::list)
        .await
        .map(|places| {
            places.iter().any(|place| {
                place
                    .kinds
                    .iter()
                    .any(|kind| kind == EventKind::NumberAlert.key())
            })
        })
        .unwrap_or(true);
    let message = context.query.get("notice").and_then(notice_words);
    let ui = Ui::current();
    let back = [
        ADMIN_DASHBOARD,
        "?id=",
        &history.dashboard.get().to_string(),
    ]
    .concat();
    let title = title_for(&history.title);
    let main = html! {
        p { a href=(back) { (BACK) } }
        h1 { (title) }
        p { (INTRO) }
        @if let Some((done, words)) = message {
            p.notice.notice-important[!done].notice-done[done] role="status" {
                strong.notice-label {
                    (ui.t(if done { Text::NoticeDone } else { Text::NoticeImportant }))
                }
                (' ')
                (words)
            }
        }
        @if !heard && !history.numbers.is_empty() {
            p.notice.notice-important role="status" {
                strong.notice-label { (ui.t(Text::NoticeImportant)) }
                (' ')
                (rule_text::NO_PLACE)
                (' ')
                a href=(ADMIN_ALERTS_PAGE) { (rule_text::NO_PLACE_LINK) }
            }
        }
        @if history.full {
            p.notice.notice-important role="status" {
                strong.notice-label { (ui.t(Text::NoticeImportant)) }
                (' ')
                (FULL)
            }
        }
        @if history.numbers.is_empty() && !history.full {
            p { (EMPTY) }
        }
        @for found in &history.numbers {
            (number(found))
            (rules_part(tile, history.private, found))
        }
    };
    page_titled(&ui, &title, false, main)
}

/// A number's alert rules (step 49c): each in words with "Delete", then a
/// form to add one, picked from menus.
pub fn rules_part(tile: i64, private: bool, found: &NumberHistory) -> Markup {
    let title = number_name(found.series.read, &found.series.name);
    let id = found.series.id.to_string();
    let field = |name: &str| format!("rule-{id}-{name}");
    let of_number = rule_text::of(&title);
    html! {
        section {
            h3 { (rule_text::HEADING) span.visually-hidden { (of_number) } }
            p { (rule_text::INTRO) }
            @if private {
                p.hint { (rule_text::PRIVATE) }
            }
            @if found.rules.is_empty() {
                p { (rule_text::NONE) }
            } @else {
                ul {
                    @for rule in &found.rules {
                        li {
                            (rule_text::listed(&title, rule))
                            @if rule.firing {
                                (' ') strong { (rule_text::ON) }
                            }
                            form method="post" action=(ADMIN_TILE_RULE_DELETE) {
                                (hidden_field("tile", &tile.to_string()))
                                (hidden_field("rule", &rule.id.to_string()))
                                button.button.button-secondary type="submit" {
                                    (rule_text::DELETE)
                                    span.visually-hidden { (rule_text::of(&rule_text::listed(&title, rule))) }
                                }
                            }
                        }
                    }
                }
            }
            @if i64::try_from(found.rules.len()).unwrap_or(i64::MAX) < rules::MAX_PER_NUMBER {
                h4 { (rule_text::ADD_HEADING) span.visually-hidden { (of_number) } }
                form method="post" action=(ADMIN_TILE_RULE_ADD) novalidate {
                    (hidden_field("tile", &tile.to_string()))
                    (hidden_field("series", &id))
                    div.field {
                        label.label for=(field("direction")) { (rule_text::DIRECTION) }
                        select.text-input id=(field("direction")) name="direction" {
                            option value=(Direction::Above.key()) { (rule_text::ABOVE) }
                            option value=(Direction::Below.key()) { (rule_text::BELOW) }
                        }
                    }
                    div.field {
                        label.label for=(field("value")) { (rule_text::VALUE) }
                        p.hint id=(field("value-hint")) { (rule_text::VALUE_HINT) }
                        input.text-input type="text" inputmode="decimal" id=(field("value"))
                            name="value" aria-describedby=(field("value-hint"));
                    }
                    div.field {
                        label.label for=(field("for")) { (rule_text::FOR) }
                        select.text-input id=(field("for")) name="for" {
                            @for minutes in rules::FOR_CHOICES {
                                option value=(minutes) selected[minutes == 5] { (rules::minutes(minutes)) }
                            }
                        }
                    }
                    div.field {
                        label.label for=(field("clear")) { (rule_text::CLEAR) }
                        select.text-input id=(field("clear")) name="clear" {
                            @for minutes in rules::CLEAR_CHOICES {
                                option value=(minutes) { (rules::minutes(minutes)) }
                            }
                        }
                    }
                    button.button type="submit" {
                        (rule_text::ADD)
                        span.visually-hidden { (of_number) }
                    }
                }
            } @else {
                p { (rule_text::NUMBER_FULL) }
            }
        }
    }
}

/// The words for `?notice=` after adding or deleting a rule, and whether
/// it worked.
fn notice_words(key: &str) -> Option<(bool, &'static str)> {
    Some(match key {
        "rule_added" => (true, rule_text::ADDED),
        "rule_deleted" => (true, rule_text::DELETED),
        "rule_bad_value" => (false, rule_text::BAD_VALUE),
        "rule_bad_minutes" => (false, rule_text::BAD_MINUTES),
        "rule_number_full" => (false, rule_text::NUMBER_FULL),
        "rule_full" => (false, rule_text::FULL),
        "rule_no_number" => (false, rule_text::NO_NUMBER),
        _ => return None,
    })
}

fn back_to(tile: i64, notice: &str) -> Response {
    redirect(
        &[
            ADMIN_TILE_HISTORY,
            "?id=",
            &tile.to_string(),
            "&notice=",
            notice,
        ]
        .concat(),
    )
}

/// `POST /admin/dashboard/tile/rule/add`.
pub async fn add_rule(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let number = |name: &str| answer(&answers, name).trim().parse::<i64>().ok();
    let (Some(tile), Some(series)) = (number("tile"), number("series")) else {
        return redirect(ADMIN_DASHBOARDS);
    };
    let Some(value) = rules::parse_value(answer(&answers, "value")) else {
        return back_to(tile, "rule_bad_value");
    };
    let (Some(direction), Some(for_minutes), Some(clear_minutes)) = (
        Direction::from_key(answer(&answers, "direction")),
        number("for"),
        number("clear"),
    ) else {
        return back_to(tile, "rule_bad_minutes");
    };
    let rule = NewRule {
        series,
        direction,
        value,
        for_minutes,
        clear_minutes,
    };
    let (from, at) = (context.from, now());
    let made = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let made = rules::add(&db, tile, &rule, Some(who.account_id().get()), at)?;
            if made.is_ok() {
                let about = rules::about(&db, series)?.unwrap_or_default();
                let words = rule_text::added_log(
                    &about,
                    &rules::Rule {
                        id: 0,
                        series,
                        direction,
                        value,
                        for_minutes,
                        clear_minutes,
                        made_by: None,
                        firing: false,
                    },
                );
                record_admin_change(
                    &db,
                    at,
                    &who,
                    Event::SettingChanged,
                    rule_text::LOG_SUBJECT,
                    Some(("", &words)),
                    from,
                )?;
            }
            db.commit()?;
            Ok(made)
        })
        .await;
    match made {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Ok(_)) => back_to(tile, "rule_added"),
        Ok(Err(refused)) => back_to(
            tile,
            match refused {
                Refused::NoNumber => "rule_no_number",
                Refused::BadValue => "rule_bad_value",
                Refused::BadMinutes => "rule_bad_minutes",
                Refused::NumberFull => "rule_number_full",
                Refused::Full => "rule_full",
            },
        ),
    }
}

/// `POST /admin/dashboard/tile/rule/delete`. Co-Admins run the site too,
/// so they may delete the Admin's rules; the Admin is told.
pub async fn delete_rule(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let number = |name: &str| answer(&answers, name).trim().parse::<i64>().ok();
    let (Some(tile), Some(id)) = (number("tile"), number("rule")) else {
        return redirect(ADMIN_DASHBOARDS);
    };
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let Some((rule, rule_tile)) = rules::find(&db, id)? else {
                return Ok(false);
            };
            if rule_tile != tile {
                return Ok(false);
            }
            let about = rules::about(&db, rule.series)?.unwrap_or_default();
            rules::remove(&db, id)?;
            let words = rule_text::deleted_log(&about, &rule);
            record_admin_change(
                &db,
                at,
                &who,
                Event::SettingChanged,
                rule_text::LOG_SUBJECT,
                Some((&words, "")),
                from,
            )?;
            // Only a rule the Admin made is told about (#138: one helper).
            if let Some(admin) = rules::made_by_admin(&db, &rule)? {
                crate::auth::tell_admin(&db, who.account_id(), at, |co_admin| {
                    rules::co_admin_words(co_admin, &admin, &about, &rule)
                })?;
            }
            db.commit()?;
            Ok(true)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(true) => back_to(tile, "rule_deleted"),
        Ok(false) => back_to(tile, "rule_no_number"),
    }
}
