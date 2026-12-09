//! Redirects in the admin backend (roadmap step 21, f29): old addresses that
//! now lead somewhere else, on Bottleship's own address or on a hosted website.
//! The rules are in [`crate::redirects`].

use axum::response::Response;
use maud::html;

use crate::auth::AdminSession;
use crate::redirects::{MAX_REDIRECTS, NewRedirect, Place, RedirectRefused};
use crate::web::confirm::Confirmed;
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_REDIRECTS, ADMIN_REDIRECTS_DELETE, answer, button_with_value, problem_for, redirect,
    server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, field_problem, notice, page, problem_list,
    submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// What an admin typed, kept to show again beside a problem.
#[derive(Default)]
struct Typed {
    place: String,
    from: String,
    to: String,
    temporary: bool,
}

/// `GET /admin/redirects`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("added") => Some((NoticeKind::Done, Text::RedirectAddedNotice)),
        Some("deleted") => Some((NoticeKind::Done, Text::RedirectDeletedNotice)),
        Some("gone") => Some((NoticeKind::Important, Text::RedirectGoneNotice)),
        _ => None,
    };
    // Temporary by default: browsers remember a permanent redirect, so a
    // typo in one is hard to undo (design review 2, #234).
    let fresh = Typed {
        temporary: true,
        ..Typed::default()
    };
    render(&who, &context, message, &[], &fresh).await
}

async fn render(
    who: &AdminSession,
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
    typed: &Typed,
) -> Response {
    let (redirects, sites) = match (
        context.redirects().list(who).await,
        context.sites().list(who).await,
    ) {
        (Err(error), _) | (_, Err(error)) => return server_error(error),
        (Ok(redirects), Ok(sites)) => (redirects, sites),
    };
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::RedirectsTitle), crate::web::ui::PageHead::lead(ui.t(Text::RedirectsIntro)).more(ui.t(Text::RedirectsIntroMore))))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }

        (crate::web::ui::section(&ui, "redirects-heading", Text::RedirectsListHeading, None, html! {
            @if redirects.is_empty() {
                (crate::web::ui::empty_state(&ui, Text::RedirectsNone, Text::RedirectsNoneHow, Some("#redirect-add")))
            } @else {
                (table_box("redirects-heading", html! {
                    table {
                        thead {
                            tr {
                                th scope="col" { (ui.t(Text::ColumnRedirectWhere)) }
                                th scope="col" { (ui.t(Text::ColumnRedirectFrom)) }
                                th scope="col" { (ui.t(Text::ColumnRedirectTo)) }
                                th scope="col" { (ui.t(Text::ColumnRedirectKind)) }
                                th scope="col" { (ui.t(Text::ColumnActions)) }
                            }
                        }
                        tbody {
                            @for entry in &redirects {
                                tr {
                                    td {
                                        @if let Some(address) = &entry.site_address {
                                            (address)
                                        } @else {
                                            (ui.t(Text::RedirectsWhereBottleship))
                                        }
                                    }
                                    th scope="row" { code { (entry.from) } }
                                    td { code { (entry.to) } }
                                    td {
                                        @if entry.permanent {
                                            (ui.t(Text::RedirectPermanent))
                                        } @else {
                                            (ui.t(Text::RedirectTemporary))
                                        }
                                    }
                                    td {
                                        (button_with_value(
                                            &ui,
                                            ADMIN_REDIRECTS_DELETE,
                                            "id",
                                            &entry.id.to_string(),
                                            Text::RedirectDeleteButton,
                                            Some((Text::ForName, &entry.from)),
                                        ))
                                    }
                                }
                            }
                        }
                    }
                }))
            }
        }))

        (crate::web::ui::section(&ui, "redirect-add", Text::RedirectsAddHeading, None, html! {
            form method="post" action=(ADMIN_REDIRECTS) novalidate {
                div.field.field-has-problem[problem_for(problems, "place").is_some()] {
                    label.label for="place" { (ui.t(Text::RedirectsWhereLabel)) }
                    @if let Some(problem) = problem_for(problems, "place") {
                        (field_problem(&ui, None, problem))
                    }
                    select.text-input #place name="place" {
                        option value="bottleship" selected[typed.place.is_empty() || typed.place == "bottleship"] {
                            (ui.t(Text::RedirectsWhereBottleship))
                        }
                        @for site in &sites {
                            @let value = format!("site-{}", site.id.get());
                            option value=(value) selected[typed.place == value] { (site.address) }
                        }
                    }
                }
                (text_field(&ui, &TextField {
                    name: "from",
                    label: Text::RedirectsFromLabel,
                    hint: Some(Text::RedirectsFromHint),
                    value: &typed.from,
                    problem: problem_for(problems, "from"),
                    autocomplete: "off",
                    input: InputKind::Username,
                }))
                (text_field(&ui, &TextField {
                    name: "to",
                    label: Text::RedirectsToLabel,
                    hint: Some(Text::RedirectsToHint),
                    value: &typed.to,
                    problem: problem_for(problems, "to"),
                    autocomplete: "off",
                    input: InputKind::Username,
                }))
                fieldset.field {
                    legend.label { (ui.t(Text::RedirectsKindLegend)) }
                    div.choices {
                        div.choice {
                            input type="radio" id="kind-permanent" name="kind" value="permanent"
                                checked[!typed.temporary];
                            label for="kind-permanent" { (ui.t(Text::RedirectPermanent)) }
                        }
                        div.choice {
                            input type="radio" id="kind-temporary" name="kind" value="temporary"
                                checked[typed.temporary];
                            label for="kind-temporary" { (ui.t(Text::RedirectTemporary)) }
                        }
                    }
                }
                (submit_button(&ui, Text::RedirectAddButton))
            }
        }))
    };
    page(&ui, Text::RedirectsTitle, !problems.is_empty(), main)
}

fn place_of(word: &str) -> Option<Place> {
    match word {
        "" | "bottleship" => Some(Place::Bottleship),
        other => other
            .strip_prefix("site-")
            .and_then(|id| id.parse::<i64>().ok())
            .map(Place::Site),
    }
}

/// `POST /admin/redirects`.
pub async fn add(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    // Asks for the password again (issue #14): a redirect can send visitors
    // to any outside address, so a stolen login cookie alone can't add one.
    let Posted { context, answers } = posted;
    let typed = Typed {
        place: answer(&answers, "place").to_string(),
        from: answer(&answers, "from").trim().to_string(),
        to: answer(&answers, "to").trim().to_string(),
        temporary: answer(&answers, "kind") == "temporary",
    };
    let Some(place) = place_of(&typed.place) else {
        return redirect(ADMIN_REDIRECTS);
    };
    let outcome = context
        .redirects()
        .add(
            &who,
            NewRedirect {
                place,
                from: &typed.from,
                to: &typed.to,
                permanent: !typed.temporary,
            },
            context.from,
            now(),
        )
        .await;
    let refused = match outcome {
        Err(error) => return server_error(error),
        Ok(Ok(())) => return redirect("/admin/redirects?notice=added"),
        Ok(Err(refused)) => refused,
    };
    let (field, text) = match refused {
        RedirectRefused::FromBad => ("from", Text::RedirectFromBad),
        RedirectRefused::ToBad => ("to", Text::RedirectToBad),
        RedirectRefused::Duplicate => ("from", Text::RedirectDuplicate),
        RedirectRefused::Itself => ("to", Text::RedirectItself),
        RedirectRefused::Loop => ("to", Text::RedirectLoop),
        RedirectRefused::TooMany => ("from", Text::RedirectTooMany { max: MAX_REDIRECTS }),
        RedirectRefused::PlaceGone => ("place", Text::RedirectPlaceGone),
    };
    render(&who, &context, None, &[Problem { field, text }], &typed).await
}

/// `POST /admin/redirects/delete`.
pub async fn delete(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_REDIRECTS);
    };
    match context
        .redirects()
        .remove(&who, id, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => redirect("/admin/redirects?notice=deleted"),
        Ok(false) => redirect("/admin/redirects?notice=gone"),
    }
}
