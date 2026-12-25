//! A check's badge (2026-12-21): the section on the check's own page, its two
//! forms, the picture while choosing, and the picture anyone can see.

use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::uptime::badges::{self, Badge, Example, Shape, Shows};
use crate::web::pages::common::{
    ADMIN_UPTIME_BADGE, ADMIN_UPTIME_BADGE_ADDRESS, ADMIN_UPTIME_BADGE_PREVIEW, ADMIN_UPTIME_CHECK,
    answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{Ui, hidden_field, secondary_button, section, submit_button};
use crate::web::{Context, Posted, now};

/// A picture, always asked for again: a badge says how things are now.
fn picture(svg: String) -> Response {
    (
        [(CONTENT_TYPE, "image/svg+xml"), (CACHE_CONTROL, "no-cache")],
        svg,
    )
        .into_response()
}

/// `GET /badge/<code>.svg`: no session. It says only what the admin chose;
/// nothing else in the address is looked at.
pub async fn show(
    context: Context,
    axum::extract::Path(file): axum::extract::Path<String>,
) -> Response {
    let at = now();
    match context
        .state
        .db
        .read(move |db| badges::drawn(db, &file, at))
        .await
    {
        Ok(Some(svg)) => picture(svg),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

/// `GET /admin/uptime/badge/preview`: the badge as the choices in the address
/// would draw it, before they are saved.
pub async fn preview(_who: AdminSession, context: Context) -> Response {
    let asked = |name: &str| context.query.get(name).unwrap_or_default().to_string();
    let Some(badge) = Badge::parse(
        &asked("shows"),
        &asked("days"),
        &asked("label"),
        &asked("shape"),
    ) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let (address, at) = (asked("address"), now());
    match context
        .state
        .db
        .read(move |db| {
            let value = badges::value(db, &address, &badge, at)?;
            Ok(badges::svg(&badge.label, &value, badge.shape).into_string())
        })
        .await
    {
        Ok(svg) => picture(svg),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}

fn back(address: &str, notice: &str) -> Response {
    redirect(
        &[
            ADMIN_UPTIME_CHECK,
            "?address=",
            &crate::web::form::percent_encode(address),
            "&notice=",
            notice,
            "#badges",
        ]
        .concat(),
    )
}

/// What a form about a check's badge does.
enum Change {
    Keep(Badge),
    Remove,
    NewAddress,
}

/// `POST /admin/uptime/badge` (two-step, logged): gives the check a badge,
/// changes it, or takes it away.
pub async fn save(who: TwoStepAdminSession, posted: Posted) -> Response {
    let answers = &posted.answers;
    let change = if answer(answers, "on").is_empty() {
        Change::Remove
    } else {
        match Badge::parse(
            answer(answers, "shows"),
            answer(answers, "days"),
            answer(answers, "label"),
            answer(answers, "shape"),
        ) {
            Some(badge) => Change::Keep(badge),
            None => return back(answer(answers, "address"), "badge-refused"),
        }
    };
    apply(who, posted, change).await
}

/// `POST /admin/uptime/badge/address` (two-step, logged): a new address for
/// the badge; the old one stops working.
pub async fn new_address(who: TwoStepAdminSession, posted: Posted) -> Response {
    apply(who, posted, Change::NewAddress).await
}

async fn apply(who: TwoStepAdminSession, posted: Posted, change: Change) -> Response {
    let Posted { context, answers } = posted;
    let address = answer(&answers, "address").to_string();
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let wanted = address.clone();
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let (kept, changed) = match &change {
                Change::Keep(badge) => {
                    let saved = badges::save(&transaction, &wanted, badge)?;
                    (saved, saved)
                }
                Change::Remove => (true, badges::remove(&transaction, &wanted)?),
                Change::NewAddress => {
                    let made = badges::new_address(&transaction, &wanted)?;
                    (made, made)
                }
            };
            if changed {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    badges::LOG_SUBJECT,
                    Some(("", &wanted)),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(kept)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(true) => back(&address, "badge-saved"),
        Ok(false) => back(&address, "badge-refused"),
    }
}

fn shows_words(shows: Shows) -> Text {
    match shows {
        Shows::Status => Text::BadgeShowsStatus,
        Shows::Uptime => Text::BadgeShowsUptime,
        Shows::Response => Text::BadgeShowsResponse,
        Shows::Certificate => Text::BadgeShowsCertificate,
    }
}

fn span_words(days: i64) -> Text {
    match days {
        1 => Text::BadgeSpanDay,
        7 => Text::BadgeSpanWeek,
        90 => Text::BadgeSpanQuarter,
        _ => Text::BadgeSpanMonth,
    }
}

fn shape_words(shape: Shape) -> Text {
    match shape {
        Shape::Round => Text::BadgeShapeRound,
        Shape::Square => Text::BadgeShapeSquare,
        Shape::Large => Text::BadgeShapeLarge,
    }
}

fn example_words(example: Example) -> Text {
    match example {
        Example::Up => Text::BadgeStateUp,
        Example::Down => Text::BadgeStateDown,
        Example::Maintenance => Text::BadgeStateMaintenance,
        Example::UnderWarn => Text::BadgeStateUnderWarn,
        Example::UnderBad => Text::BadgeStateUnderBad,
        Example::CertSoon => Text::BadgeStateCertSoon,
        Example::Unknown => Text::BadgeStateUnknown,
    }
}

/// The badge's whole address, as the outside sees it.
pub async fn whole_address(context: &Context, code: &str) -> String {
    let path = badges::path(code);
    match super::email_links::full_link(&context.state, &path).await {
        Some(link) => link,
        None => context.host.as_ref().map_or_else(
            || path.clone(),
            |host| [context.scheme.as_str(), "://", host, &path].concat(),
        ),
    }
}

/// The Badges section of a check's page. `saved` is the badge's whole address
/// and its choices, if it has one.
pub fn badge_section(ui: &Ui, address: &str, saved: Option<&(String, Badge)>) -> Markup {
    let usual = Badge::default();
    let badge = saved.map_or(&usual, |(_, badge)| badge);
    let encode = crate::web::form::percent_encode;
    let now_drawn = [
        ADMIN_UPTIME_BADGE_PREVIEW,
        "?address=",
        &encode(address),
        "&shows=",
        badge.shows.word(),
        "&days=",
        &badge.days.to_string(),
        "&label=",
        &encode(&badge.label),
        "&shape=",
        badge.shape.word(),
    ]
    .concat();
    section(
        ui,
        "badges",
        Text::BadgesHeading,
        Some(html! { (ui.t(Text::BadgesHint)) }),
        html! {
            form #badge-form method="post" action=(ADMIN_UPTIME_BADGE) data-preview=(ADMIN_UPTIME_BADGE_PREVIEW) {
                (hidden_field("address", address))
                div.choice {
                    input type="checkbox" #badge-on name="on" value="on" checked[saved.is_some()];
                    label for="badge-on" { (ui.t(Text::BadgeOnLabel)) }
                }
                div.badge-row {
                    div.field {
                        label.label for="badge-shows" { (ui.t(Text::BadgeShowsLabel)) }
                        select.text-input #badge-shows name="shows" {
                            @for shows in Shows::ALL {
                                option value=(shows.word()) selected[shows == badge.shows] { (ui.t(shows_words(shows))) }
                            }
                        }
                    }
                    div.field #badge-days-field {
                        label.label for="badge-days" { (ui.t(Text::BadgeSpanLabel)) }
                        select.text-input #badge-days name="days" {
                            @for days in badges::SPANS {
                                option value=(days) selected[days == badge.days] { (ui.t(span_words(days))) }
                            }
                        }
                    }
                    div.field {
                        label.label for="badge-label" { (ui.t(Text::BadgeWordsLabel)) }
                        input.text-input type="text" #badge-label name="label" value=(badge.label) maxlength=(badges::MOST_LABEL_CHARS) autocomplete="off";
                    }
                    div.field {
                        label.label for="badge-shape" { (ui.t(Text::BadgeShapeLabel)) }
                        select.text-input #badge-shape name="shape" {
                            @for shape in Shape::ALL {
                                option value=(shape.word()) selected[shape == badge.shape] { (ui.t(shape_words(shape))) }
                            }
                        }
                    }
                }
                div.badge-preview {
                    img #badge-preview src=(now_drawn) alt=(ui.t(Text::BadgePreviewAlt));
                }
                (submit_button(ui, Text::BadgeSaveButton))
            }
            @if let Some((url, badge)) = saved {
                @let (markdown, page_html) = badges::lines(url, &badge.label);
                div.badge-lines {
                    @for (id, name, line) in [
                        ("badge-line-address", Text::BadgeLineAddress, url),
                        ("badge-line-markdown", Text::BadgeLineMarkdown, &markdown),
                        ("badge-line-html", Text::BadgeLineHtml, &page_html),
                    ] {
                        strong { (ui.t(name)) }
                        code #(id) tabindex="0" { (line) }
                        button.button.button-secondary type="button" data-copy=(id)
                            data-copied=(ui.t(Text::CopiedNotice)) hidden {
                            (ui.t(Text::CopyButton)) span.visually-hidden { (' ') (ui.t(name)) }
                        }
                    }
                }
                form method="post" action=(ADMIN_UPTIME_BADGE_ADDRESS) {
                    (hidden_field("address", address))
                    p.hint { (ui.t(Text::BadgeNewAddressHint)) }
                    (secondary_button(ui, Text::BadgeNewAddressButton, None))
                }
            }
            h3 { (ui.t(Text::BadgeStatesHeading)) }
            div.badge-states {
                @for (shows, value, example) in badges::examples() {
                    figure {
                        (badges::svg(shows.word(), &value, Shape::Round))
                        figcaption { (ui.t(example_words(example))) }
                    }
                }
            }
            script src=(crate::web::assets::BADGE_FORM_SCRIPT_PATH) defer {}
        },
    )
}
