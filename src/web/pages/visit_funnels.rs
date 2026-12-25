//! Counted links and step funnels on the Visits page (job 7, part A): the
//! public `/go/<name>` address, the admin forms, and the section that shows
//! each funnel's steps. Counts by day only; see `visits::funnels`.

use axum::extract::Path;
use axum::http::header::{LOCATION, USER_AGENT};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::visits::funnels::{self, Counted, Funnel, Link, Refused, SMALL, Step};
use crate::visits::is_robot;
use crate::web::Posted;
use crate::web::now;
use crate::web::pages::common::{ADMIN_VISITS_FUNNELS, GO_PREFIX, answer, redirect, server_error};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, TextField, Ui, hidden_field, notice, secondary_button, text_field,
    text_field_as,
};

const BACK: &str = "/admin/visits";

/// `GET /go/{name}`: counts the link for today (never a robot) and sends the
/// visitor on, adding nothing to where they are sent.
pub async fn go(
    Path(name): Path<String>,
    headers: HeaderMap,
    context: crate::web::Context,
) -> Response {
    // Counted links still send people on while counting is off; they just
    // count nothing, so no printed link breaks.
    let robot = !context.state.visits.is_on()
        || headers
            .get(USER_AGENT)
            .and_then(|agent| agent.to_str().ok())
            .is_some_and(is_robot);
    let at = now();
    let day = context.state.visits.today(at);
    // A read first: a name that isn't a link never takes the write
    // connection. Only a real link that is being counted does.
    let asked = name.clone();
    let looked = context
        .state
        .db
        .read(move |db| funnels::target_of(db, &asked))
        .await;
    let found = match looked {
        Ok(Some(target)) if robot => Ok(Some(target)),
        Ok(Some(_)) => {
            context
                .state
                .db
                .call(move |db| funnels::hit(db, &name, &day))
                .await
        }
        other => other,
    };
    match found {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => not_found(),
        Ok(Some(target)) => match HeaderValue::from_str(&target) {
            Ok(location) => (StatusCode::FOUND, [(LOCATION, location)]).into_response(),
            Err(_) => not_found(),
        },
    }
}

fn code(refused: Refused) -> &'static str {
    match refused {
        Refused::NameBad => "name",
        Refused::NameTaken => "taken",
        Refused::TargetBad => "target",
        Refused::TooMany => "many",
        Refused::StepsBad => "steps",
        Refused::NoSuchLink => "nolink",
    }
}

/// `POST /admin/visits/funnels`.
pub async fn save(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let action = answer(&answers, "do").to_string();
    let name = answer(&answers, "name").trim().to_string();
    let target = answer(&answers, "target").trim().to_string();
    let steps = answer(&answers, "steps").to_string();
    let id = answer(&answers, "id").trim().parse::<i64>().ok();
    let at = now();
    let done = context
        .state
        .db
        .call(move |db| {
            Ok(match action.as_str() {
                "add_link" => funnels::add_link(db, &name, &target, at)?,
                "delete_link" => {
                    funnels::delete_link(db, &name)?;
                    Ok(())
                }
                "add_funnel" => funnels::add_funnel(db, &name, &steps, at)?,
                "delete_funnel" => {
                    if let Some(id) = id {
                        funnels::delete_funnel(db, id)?;
                    }
                    Ok(())
                }
                _ => Ok(()),
            })
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Ok(())) => redirect(&[BACK, "?funnel_notice=done#funnels"].concat()),
        Ok(Err(refused)) => {
            redirect(&[BACK, "?funnel_notice=", code(refused), "#funnels"].concat())
        }
    }
}

/// A count for an admin page: under five is only said to be few.
fn shown(ui: &Ui, count: i64) -> String {
    if count < SMALL {
        ui.t(Text::FunnelFewer).into_owned()
    } else {
        count.to_string()
    }
}

fn funnel_box(ui: &Ui, funnel: &Funnel, result: &[Counted]) -> Markup {
    html! {
        section.funnel aria-labelledby=(format!("funnel-{}", funnel.id)) {
            h4 id=(format!("funnel-{}", funnel.id)) { (funnel.name) }
            ol.funnel-steps {
                @for row in result {
                    li {
                        span.funnel-step { (row.step.text()) }
                        span.funnel-count { (shown(ui, row.count)) }
                        @if let Some(dropped) = row.dropped {
                            @if dropped < SMALL {
                                span.funnel-drop { (ui.t(Text::FunnelDropFew)) }
                            } @else {
                                span.funnel-drop { (ui.t(Text::FunnelDrop { count: dropped })) }
                            }
                        }
                    }
                }
            }
            form method="post" action=(ADMIN_VISITS_FUNNELS) {
                (hidden_field("do", "delete_funnel"))
                (hidden_field("id", &funnel.id.to_string()))
                (secondary_button(ui, Text::FunnelDelete, None))
            }
        }
    }
}

fn link_row(ui: &Ui, link: &Link, count: i64) -> Markup {
    html! {
        tr {
            th scope="row" { code { (GO_PREFIX) (link.name) } }
            td { (link.target) }
            td { (shown(ui, count)) }
            td {
                form method="post" action=(ADMIN_VISITS_FUNNELS) {
                    (hidden_field("do", "delete_link"))
                    (hidden_field("name", &link.name))
                    (secondary_button(ui, Text::FunnelLinkDelete, None))
                }
            }
        }
    }
}

/// The section: what the numbers mean, the funnels, the counted links and
/// the two forms. `links` and `funnels` come with their counts for the range.
pub fn section(
    ui: &Ui,
    said: Option<&str>,
    links: &[(Link, i64)],
    funnels: &[(Funnel, Vec<Counted>)],
) -> Markup {
    let message = match said {
        Some("done") => Some((NoticeKind::Done, Text::FunnelDone)),
        Some("name") => Some((NoticeKind::Important, Text::FunnelNameBad)),
        Some("taken") => Some((NoticeKind::Important, Text::FunnelNameTaken)),
        Some("target") => Some((NoticeKind::Important, Text::FunnelTargetBad)),
        Some("many") => Some((NoticeKind::Important, Text::FunnelTooMany)),
        Some("steps") => Some((NoticeKind::Important, Text::FunnelStepsBad)),
        Some("nolink") => Some((NoticeKind::Important, Text::FunnelNoLink)),
        _ => None,
    };
    html! {
        h2 #funnels { (ui.t(Text::FunnelHeading)) }
        p { (ui.t(Text::FunnelIntro)) }
        p.hint { (ui.t(Text::FunnelHonest)) }
        @if let Some((kind, text)) = message { (notice(ui, kind, text)) }
        @for (funnel, result) in funnels { (funnel_box(ui, funnel, result)) }
        @if !links.is_empty() {
            h3 { (ui.t(Text::FunnelLinksHeading)) }
            div.table-wrap {
                table {
                    thead { tr {
                        th scope="col" { (ui.t(Text::FunnelLinkAddress)) }
                        th scope="col" { (ui.t(Text::FunnelLinkTarget)) }
                        th scope="col" { (ui.t(Text::FunnelLinkCount)) }
                        th scope="col" { span.visually-hidden { (ui.t(Text::ColumnActions)) } }
                    } }
                    tbody { @for (link, count) in links { (link_row(ui, link, *count)) } }
                }
            }
        }
        h3 { (ui.t(Text::FunnelAddLinkHeading)) }
        form method="post" action=(ADMIN_VISITS_FUNNELS) {
            (hidden_field("do", "add_link"))
            // Both forms post `name`; each box needs an id of its own.
            (text_field_as(ui, &TextField { name: "name", label: Text::FunnelLinkNameLabel, hint: None, value: "", problem: None, autocomplete: "off", input: InputKind::Username }, Some(ui.t(Text::FunnelLinkNameHint).into_owned()), "link-name"))
            (text_field(ui, &TextField { name: "target", label: Text::FunnelLinkTargetLabel, hint: Some(Text::FunnelLinkTargetHint), value: "", problem: None, autocomplete: "off", input: InputKind::Username }))
            (secondary_button(ui, Text::FunnelAddLinkButton, None))
        }
        h3 { (ui.t(Text::FunnelAddHeading)) }
        form method="post" action=(ADMIN_VISITS_FUNNELS) {
            (hidden_field("do", "add_funnel"))
            (text_field(ui, &TextField { name: "name", label: Text::FunnelNameLabel, hint: None, value: "", problem: None, autocomplete: "off", input: InputKind::Text }))
            div.field {
                label for="funnel-steps" { (ui.t(Text::FunnelStepsLabel)) }
                p.hint id="funnel-steps-hint" { (ui.t(Text::FunnelStepsHint)) }
                textarea id="funnel-steps" name="steps" rows="4" maxlength="1000" aria-describedby="funnel-steps-hint" {}
            }
            (secondary_button(ui, Text::FunnelAddButton, None))
        }
    }
}

/// The links with their counts, and the funnels with each step counted.
pub type Loaded = (Vec<(Link, i64)>, Vec<(Funnel, Vec<Counted>)>);

/// Loads the links and funnels with their counts from `first` to `last`.
pub fn load(db: &rusqlite::Connection, first: &str, last: &str) -> rusqlite::Result<Loaded> {
    let mut with_counts = Vec::new();
    for link in funnels::links(db)? {
        let count = funnels::count(db, &Step::Link(link.name.clone()), first, last)?;
        with_counts.push((link, count));
    }
    let mut shown = Vec::new();
    for funnel in funnels::funnels(db)? {
        let result = funnels::counted(db, &funnel, first, last)?;
        shown.push((funnel, result));
    }
    Ok((with_counts, shown))
}

fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}
