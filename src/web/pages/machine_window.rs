//! A machine's update window and the updates waiting for it, on its
//! Settings page (containers C2 task 14, spec 4.4).

use axum::response::Response;
use jiff::tz::TimeZone;
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::update_window::{self, Queued, Window};
use crate::machines::{self, Machine, words};
use crate::web::Posted;
use crate::web::confirm::Confirmed;
use crate::web::pages::admin_machines::owners_machine_for_co_admin;
use crate::web::pages::common::{
    ADMIN_MACHINE, ADMIN_MACHINES, ADMIN_MACHINES_QUEUE_CANCEL, ADMIN_MACHINES_WINDOW, answer,
    redirect,
};
use crate::web::ui::hidden_field;

fn time_text(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// "HH:MM" from a time box, as minutes after midnight.
fn minute_of(text: &str) -> Option<u16> {
    let (hour, minute) = text.trim().split_once(':')?;
    let (hour, minute): (u16, u16) = (hour.parse().ok()?, minute.get(..2)?.parse().ok()?);
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

/// The section, under Registry logins.
pub fn section(
    machine: &Machine,
    window: Option<&Window>,
    queued: &[Queued],
    zone: &TimeZone,
) -> Markup {
    if !machine.paired {
        return html! {};
    }
    let days = window.map_or(0, |window| window.days);
    let start = window.map_or(3 * 60, |window| window.start_minute);
    let hours = window.map_or(2, |window| window.hours);
    let next = window.and_then(|window| update_window::next_open(window, crate::web::now(), zone));
    html! {
        section.update-window aria-labelledby="window" {
            h2 #window { (words::WINDOW_HEADING) }
            p { (words::WINDOW_INTRO) (crate::machines::words::SPACE) (words::WINDOW_ZONE_NOTE) }
            @if let Some(next) = next {
                p { strong { (words::updates_next_window(&update_window::shown(next, zone))) } }
            }
            form.window-form method="post" action=(ADMIN_MACHINES_WINDOW) {
                (hidden_field("id", &machine.id))
                fieldset.window-days {
                    legend { (words::WINDOW_DAYS) }
                    @for (bit, name) in words::WINDOW_DAY_NAMES.iter().enumerate() {
                        @let field = format!("window-day-{bit}");
                        span.checkbox-row {
                            input type="checkbox" name="day" value=(bit) id=(field) checked[days & (1 << bit) != 0];
                            label for=(field) { (name) }
                        }
                    }
                }
                div.field {
                    label for="window-start" { (words::WINDOW_STARTS) }
                    input.text-input #window-start type="time" name="start" value=(time_text(start)) required;
                }
                div.field {
                    label for="window-hours" { (words::WINDOW_HOURS) }
                    input.text-input #window-hours type="number" name="hours" min="1" max=(update_window::MAX_HOURS) value=(hours) required;
                }
                div.window-buttons {
                    button.button type="submit" name="do" value="save" { (words::WINDOW_SAVE) }
                    @if window.is_some() {
                        button.button.button-secondary type="submit" name="do" value="remove" formnovalidate { (words::WINDOW_REMOVE) }
                    }
                }
            }
            h3 { (words::WINDOW_QUEUE_HEADING) }
            @if queued.is_empty() {
                p { (words::WINDOW_QUEUE_NONE) }
            } @else {
                @if queued.iter().any(|item| item.missed) { p.notice.notice-important { (words::UPDATES_MISSED) } }
                ul.plain-list.window-queue {
                    @for item in queued {
                        li {
                            code { (item.container) }
                            form.inline-form method="post" action=(ADMIN_MACHINES_QUEUE_CANCEL) {
                                (hidden_field("id", &machine.id))
                                (hidden_field("item", &item.id.to_string()))
                                button.button.button-secondary type="submit" { (words::WINDOW_CANCEL) }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn back(id: &str, ok: bool, said: String) -> Response {
    let token = machines::keep_answer(ok, said);
    redirect(&[ADMIN_MACHINE, "?id=", id, "&answer=", &token, "#window"].concat())
}

async fn log(
    context: &crate::web::Context,
    admin: crate::auth::AdminSession,
    id: &str,
    what: String,
) {
    let (from, at, machine) = (context.from, crate::web::now(), id.to_string());
    let recorded = context
        .state
        .db
        .call(move |db| {
            let name = machines::get(db, &machine)?
                .map(|m| m.name)
                .unwrap_or_default();
            record_admin_change(
                db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((&name, &what)),
                from,
            )
        })
        .await;
    if let Err(error) = recorded {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
}

/// `POST /admin/machines/window`: save or remove the window.
pub async fn save(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    if owners_machine_for_co_admin(&context, admin.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let machine = id.clone();
    if answer(&answers, "do") == "remove" {
        let cleared = context
            .state
            .db
            .call(move |db| update_window::clear(db, &machine))
            .await;
        if let Err(error) = cleared {
            crate::web::log_problem(&crate::auth::AuthError::Db(error));
            return back(&id, false, words::WINDOW_BAD_TIME.to_string());
        }
        log(&context, admin, &id, words::WINDOW_REMOVED.to_string()).await;
        return back(&id, true, words::WINDOW_REMOVED.to_string());
    }
    let days = answers
        .all("day")
        .filter_map(|day| day.parse::<u8>().ok())
        .filter(|day| *day < 7)
        .fold(0u8, |days, day| days | (1 << day));
    let start = minute_of(answer(&answers, "start"));
    let hours = answer(&answers, "hours").trim().parse::<u8>().ok();
    let window = match (start, hours) {
        (Some(start), Some(hours)) => Window::checked(days, start, hours),
        _ => Err(words::WINDOW_BAD_TIME),
    };
    let window = match window {
        Ok(window) => window,
        Err(why) => return back(&id, false, why.to_string()),
    };
    let saved = context
        .state
        .db
        .call(move |db| update_window::set(db, &machine, &window))
        .await;
    if let Err(error) = saved {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
        return back(&id, false, words::WINDOW_BAD_TIME.to_string());
    }
    log(&context, admin, &id, words::WINDOW_SAVED.to_string()).await;
    back(&id, true, words::WINDOW_SAVED.to_string())
}

/// `POST /admin/machines/queue-cancel`: cancels one waiting update.
pub async fn cancel(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    if owners_machine_for_co_admin(&context, admin.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let Ok(item) = answer(&answers, "item").parse::<i64>() else {
        return back(&id, false, words::WINDOW_QUEUE_NONE.to_string());
    };
    let machine = id.clone();
    let now = crate::web::now();
    let cancelled = context
        .state
        .db
        .call(move |db| update_window::cancel(db, item, &machine, now))
        .await;
    match cancelled {
        Ok(true) => {
            log(&context, admin, &id, words::WINDOW_CANCELLED.to_string()).await;
            back(&id, true, words::WINDOW_CANCELLED.to_string())
        }
        Ok(false) => back(&id, false, words::WINDOW_QUEUE_NONE.to_string()),
        Err(error) => {
            crate::web::log_problem(&crate::auth::AuthError::Db(error));
            back(&id, false, words::WINDOW_QUEUE_NONE.to_string())
        }
    }
}

#[cfg(test)]
#[path = "../machine_window_tests.rs"]
mod tests;
