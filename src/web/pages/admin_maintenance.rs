//! Admin → Maintenance (roadmap step 22, f16): switch a website, an app
//! behind the login gate, or the whole site to a friendly "back soon" page.
//! Admins and Co-Admins still get in. Switching the whole site on asks for
//! "Confirm it's you" (issue #14); switching anything off never does, so
//! nobody is ever slowed down getting the site back.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, Event};
use crate::maintenance::{Place, Refused, log_name};
use crate::web::clock::{Moment, parse_local};
use crate::web::confirm::Confirmed;
use crate::web::form::FormAnswers;
use crate::web::pages::common::{
    ADMIN_MAINTENANCE, ADMIN_MAINTENANCE_OFF, ADMIN_MAINTENANCE_SITE, answer, button_with_value,
    problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, danger_button, field_problem, labelled_value,
    notice, page, problem_list, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// What the forms hold, as typed.
#[derive(Debug, Clone, Default)]
struct Form {
    place: String,
    message: String,
    until: String,
}

/// The names of the boxes in each of the two forms (they share a page, so
/// their ids must differ).
#[derive(Debug, Clone, Copy)]
struct Boxes {
    message: &'static str,
    until: &'static str,
}

const ONE: Boxes = Boxes {
    message: "message",
    until: "until",
};
const SITE: Boxes = Boxes {
    message: "site_message",
    until: "site_until",
};

impl Form {
    fn from_answers(answers: &FormAnswers, boxes: Boxes) -> Self {
        Self {
            place: answer(answers, "place").to_string(),
            message: answer(answers, boxes.message).to_string(),
            until: answer(answers, boxes.until).to_string(),
        }
    }
}

/// `GET /admin/maintenance`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let saved = match context.query.get("notice") {
        Some("on") => Some(Text::MaintenanceOnNotice),
        Some("off") => Some(Text::MaintenanceOffNotice),
        _ => None,
    };
    render(&who, &context, &Form::default(), saved, &[]).await
}

/// Everything the page needs to name a place.
struct Names {
    websites: Vec<(Place, String)>,
    apps: Vec<(Place, String)>,
}

impl Names {
    fn name(&self, place: Place) -> Option<&str> {
        self.websites
            .iter()
            .chain(&self.apps)
            .find(|(found, _)| *found == place)
            .map(|(_, name)| name.as_str())
    }
}

async fn names(who: &AdminSession, context: &Context) -> Result<Names, Box<Response>> {
    let sites = context
        .state
        .sites()
        .list(who)
        .await
        .map_err(|error| Box::new(server_error(error)))?;
    let apps = context
        .state
        .apps()
        .list()
        .await
        .map_err(|error| Box::new(server_error(error)))?;
    Ok(Names {
        websites: sites
            .into_iter()
            .map(|site| (Place::Website(site.id), site.address))
            .collect(),
        apps: apps
            .into_iter()
            .map(|app| {
                (
                    Place::App(app.id),
                    crate::maintenance::app_label(&app.name, &app.address),
                )
            })
            .collect(),
    })
}

async fn render(
    who: &AdminSession,
    context: &Context,
    form: &Form,
    saved: Option<Text>,
    problems: &[Problem],
) -> Response {
    let names = match names(who, context).await {
        Ok(names) => names,
        Err(response) => return *response,
    };
    let on = match context.state.maintenance().all().await {
        Ok(on) => on,
        Err(error) => return server_error(error),
    };
    let ui = Ui::current();
    let site_on = on.iter().find(|(place, _)| *place == Place::Site);
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::MaintenanceTitle), crate::web::ui::PageHead::lead(ui.t(Text::MaintenanceIntro)).more(ui.t(Text::MaintenanceIntroMore))))
        @if let Some(saved) = saved {
            (notice(&ui, NoticeKind::Done, saved))
        }

        (crate::web::ui::section(&ui, "maintenance-now", Text::MaintenanceNowHeading, None, html! {
            @if on.is_empty() {
                p { (ui.t(Text::MaintenanceNoneOn)) }
            } @else {
                ul {
                    @for (place, what) in &on {
                        li {
                            @let label = match place {
                                Place::Site => ui.t(Text::MaintenanceWholeSite).into_owned(),
                                other => names.name(*other).unwrap_or_default().to_string(),
                            };
                            p { strong { (label) } }
                            @if !what.message.is_empty() {
                                p { (what.message) }
                            }
                            @if let Some(until) = what.until {
                                (labelled_value(&ui, Text::MaintenanceUntilLabel, &Moment::in_zone(until, &ui.time_zone).shown))
                            }
                            (button_with_value(&ui, ADMIN_MAINTENANCE_OFF, "place", &place.key(), Text::MaintenanceOffButton, Some((Text::MaintenanceContext, &label))))
                        }
                    }
                }
            }
        }))

        (crate::web::ui::section(&ui, "maintenance-site", Text::MaintenanceSiteHeading, Some(html! { (ui.t(Text::MaintenanceSiteIntro)) }), html! {
            @if site_on.is_none() {
                form method="post" action=(ADMIN_MAINTENANCE_SITE) novalidate {
                    (fields(&ui, form, problems, SITE))
                    (danger_button(&ui, Text::MaintenanceSiteOnButton))
                }
            }
        }))

        (crate::web::ui::section(&ui, "maintenance-one", Text::MaintenanceOneHeading, None, html! {
            @if names.websites.is_empty() && names.apps.is_empty() {
                p { (ui.t(Text::MaintenanceNothingToChoose)) }
            } @else {
                form method="post" action=(ADMIN_MAINTENANCE) novalidate {
                    (place_select(&ui, form, &names, problems))
                    (fields(&ui, form, problems, ONE))
                    (submit_button(&ui, Text::MaintenanceOnButton))
                }
            }
        }))
    };
    page(&ui, Text::MaintenanceTitle, !problems.is_empty(), main)
}

fn place_select(ui: &Ui, form: &Form, names: &Names, problems: &[Problem]) -> Markup {
    let problem = problem_for(problems, "place");
    html! {
        div.field.field-has-problem[problem.is_some()] {
            label.label for="place" { (ui.t(Text::MaintenancePlaceLabel)) }
            @if let Some(problem) = problem {
                (field_problem(ui, Some("place-problem"), problem))
            }
            select.text-input #place name="place" aria-invalid=[problem.map(|_| "true")] {
                @if !names.websites.is_empty() {
                    optgroup label=(ui.t(Text::MaintenanceWebsitesGroup)) {
                        @for (place, name) in &names.websites {
                            option value=(place.key()) selected[place.key() == form.place] { (name) }
                        }
                    }
                }
                @if !names.apps.is_empty() {
                    optgroup label=(ui.t(Text::MaintenanceAppsGroup)) {
                        @for (place, name) in &names.apps {
                            option value=(place.key()) selected[place.key() == form.place] { (name) }
                        }
                    }
                }
            }
        }
    }
}

/// The message and expected-end boxes of one of the forms.
fn fields(ui: &Ui, form: &Form, problems: &[Problem], boxes: Boxes) -> Markup {
    let hint = format!("{}-hint", boxes.message);
    html! {
        div.field.field-has-problem[problem_for(problems, boxes.message).is_some()] {
            label.label for=(boxes.message) { (ui.t(Text::MaintenanceMessageLabel)) }
            p.hint id=(hint) {
                (ui.t(Text::MaintenanceMessageHint { max: crate::announcements::MAX_MESSAGE_CHARS }))
            }
            @if let Some(problem) = problem_for(problems, boxes.message) {
                (field_problem(ui, None, problem))
            }
            textarea.text-input id=(boxes.message) name=(boxes.message) rows="3"
                aria-describedby=(hint) { (form.message) }
        }
        (text_field(ui, &TextField {
            name: boxes.until,
            label: Text::MaintenanceUntilInputLabel,
            hint: Some(Text::MaintenanceUntilHint),
            value: &form.until,
            problem: problem_for(problems, boxes.until),
            autocomplete: "off",
            input: InputKind::DateTime,
        }))
    }
}

fn refusal(refused: Refused, boxes: Boxes) -> Problem {
    match refused {
        Refused::MessageTooLong => Problem {
            field: boxes.message,
            text: Text::MaintenanceMessageTooLong {
                max: crate::announcements::MAX_MESSAGE_CHARS,
            },
        },
        Refused::UntilBad => Problem {
            field: boxes.until,
            text: Text::AnnouncementNotADate,
        },
        Refused::UntilInThePast => Problem {
            field: boxes.until,
            text: Text::MaintenanceUntilInThePast,
        },
        Refused::NoSuchPlace => Problem {
            field: "place",
            text: Text::MaintenanceNoSuchPlace,
        },
    }
}

/// Switches `place` on from a form, logging it.
async fn switch(
    who: &AdminSession,
    context: &Context,
    place: Place,
    form: &Form,
    boxes: Boxes,
) -> Response {
    let ui = Ui::current();
    let at = now();
    let until = if form.until.trim().is_empty() {
        Ok(None)
    } else {
        parse_local(&form.until, &ui.time_zone).map(Some).ok_or(())
    };
    let name = match place {
        Place::Site => String::new(),
        other => match names(who, context).await {
            Ok(names) => names.name(other).map(str::to_string),
            Err(response) => return *response,
        }
        .unwrap_or_default(),
    };
    match context
        .state
        .maintenance()
        .switch_on(who, place, &form.message, until, at)
        .await
    {
        Err(error) => server_error(error),
        Ok(Err(refused)) => render(who, context, form, None, &[refusal(refused, boxes)]).await,
        Ok(Ok(())) => {
            log(context, who, Event::MaintenanceOn, &log_name(place, &name)).await;
            redirect("/admin/maintenance?notice=on")
        }
    }
}

async fn log(context: &Context, who: &AdminSession, event: Event, what: &str) {
    if let Err(error) = context
        .state
        .auth
        .log_admin_change(who, event, Some(what.to_string()), context.from, now())
        .await
    {
        crate::mail::log_not_logged(&error);
    }
}

/// `POST /admin/maintenance`: one website or app.
pub async fn switch_on(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let form = Form::from_answers(&answers, ONE);
    match Place::from_key(&form.place) {
        // The whole site has its own form, which asks "Confirm it's you".
        Some(Place::Site) | None => {
            render(
                &who,
                &context,
                &form,
                None,
                &[refusal(Refused::NoSuchPlace, ONE)],
            )
            .await
        }
        Some(place) => switch(&who, &context, place, &form, ONE).await,
    }
}

/// `POST /admin/maintenance/site`: the whole site. Asks for the password
/// again unless this browser confirmed lately.
pub async fn switch_on_site(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let form = Form::from_answers(&answers, SITE);
    switch(&who, &context, Place::Site, &form, SITE).await
}

/// `POST /admin/maintenance/off`. Never asks for the password.
pub async fn switch_off(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(place) = Place::from_key(answer(&answers, "place")) else {
        return redirect(ADMIN_MAINTENANCE);
    };
    let name = match names(&who, &context).await {
        Ok(names) => names.name(place).unwrap_or_default().to_string(),
        Err(response) => return *response,
    };
    match context.state.maintenance().switch_off(place).await {
        Err(error) => server_error(error),
        Ok(false) => redirect(ADMIN_MAINTENANCE),
        Ok(true) => {
            log(
                &context,
                &who,
                Event::MaintenanceOff,
                &log_name(place, &name),
            )
            .await;
            redirect("/admin/maintenance?notice=off")
        }
    }
}
