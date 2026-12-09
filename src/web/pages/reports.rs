//! Report to Admin and Report to Dev (#468). `/report` is for everyone
//! signed in: a form that goes to the admins, and a link to the project's
//! public tracker. Admins read, answer and close reports under Settings,
//! Reports. The words of a report are shown as text, never as markup.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, AuthError, Session, UserSession};
use crate::reports::{self, DevShownTo, Kind, Refused, Report, Status};
use crate::web::pages::common::{
    ACCOUNT, ADMIN_REPORTS, ADMIN_REPORTS_DELETE, ADMIN_REPORTS_DEV, ADMIN_REPORTS_REPLY,
    ADMIN_REPORTS_STATUS, REPORT, answer, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    Choice, InputKind, NoticeKind, PageHead, Problem, TextField, Ui, choices, empty_state,
    field_problem, hidden_field, notice, page, page_head, problem_list, secondary_button,
    submit_button, text_field,
};
use crate::web::{Context, Posted, now};

fn is_admin(context: &Context) -> bool {
    matches!(
        context.session,
        Some(Session::Admin(_) | Session::TwoStepAdmin(_))
    )
}

/// What the form held, to show it again after a problem.
#[derive(Default)]
struct Typed {
    kind: String,
    title: String,
    body: String,
    page: String,
}

/// `GET /report`: the two choices.
pub async fn show(_who: UserSession, context: Context) -> Response {
    let page_from = context.query.get("page").unwrap_or_default().to_string();
    let typed = Typed {
        kind: Kind::Problem.key().to_string(),
        page: reports::tidy_page(&page_from),
        ..Typed::default()
    };
    let sent = context.query.get("notice") == Some("sent");
    render(&context, &typed, &[], sent).await
}

async fn render(context: &Context, typed: &Typed, problems: &[Problem], sent: bool) -> Response {
    let admin = is_admin(context);
    let shown = match context.state.db.read(reports::dev_shown_to).await {
        Ok(shown) => shown,
        Err(error) => return server_error(AuthError::Db(error)),
    };
    let ui = Ui::current();
    let where_from = if typed.page.is_empty() {
        ui.t(Text::ReportNoPage).into_owned()
    } else {
        typed.page.clone()
    };
    let main = html! {
        (page_head(&ui, &ui.t(Text::ReportTitle), PageHead::lead(ui.t(Text::ReportLead))))
        (problem_list(&ui, problems))
        @if sent {
            (notice(&ui, NoticeKind::Done, Text::ReportSentNotice))
        }
        section.card.part aria-labelledby="to-admin" {
            h2 #to-admin { (ui.t(Text::ReportToAdminHeading)) }
            p.hint { (ui.t(Text::ReportToAdminHint)) }
            form method="post" action=(REPORT) novalidate {
                (hidden_field("page", &typed.page))
                (choices(&ui, "kind", Text::ReportKindLegend, &[
                    Choice { value: "problem", label: Text::ReportKindProblem },
                    Choice { value: "request", label: Text::ReportKindRequest },
                ], &typed.kind))
                (text_field(&ui, &TextField {
                    name: "title",
                    label: Text::ReportTitleLabel,
                    hint: Some(Text::ReportTitleHint),
                    value: &typed.title,
                    problem: problem_for(problems, "title"),
                    autocomplete: "off",
                    input: InputKind::Text,
                }))
                @let body_problem = problem_for(problems, "body");
                div.field.field-has-problem[body_problem.is_some()] {
                    label.label for="body" { (ui.t(Text::ReportBodyLabel)) }
                    p.hint #body-hint { (ui.t(Text::ReportBodyHint)) }
                    @if let Some(problem) = body_problem {
                        (field_problem(&ui, Some("body-problem"), problem))
                    }
                    textarea.text-input #body name="body" rows="6" maxlength=(reports::MAX_BODY)
                        aria-describedby="body-hint" { (typed.body) }
                }
                // What goes with it, said before sending (docs/PRIVACY.md).
                p.hint {
                    (ui.t(Text::ReportSentWith)) (' ')
                    code { (where_from) } (' ') ("·") (' ')
                    (ui.t(Text::ReportVersionWord)) (' ') code { (crate::VERSION) }
                }
                (submit_button(&ui, Text::ReportSendButton))
            }
            p { a href=([ACCOUNT, "#reports"].concat()) { (ui.t(Text::ReportYoursLink)) } }
        }
        @if shown.shows_to(admin) {
            section.card.part aria-labelledby="to-dev" {
                h2 #to-dev { (ui.t(Text::ReportToDevHeading)) }
                p.hint { (ui.t(Text::ReportToDevHint)) }
                p {
                    a.button.button-secondary href=(reports::dev_link()) target="_blank" rel="noreferrer" {
                        (ui.t(Text::ReportToDevLink))
                    }
                }
                p.hint { (ui.t_with(Text::ReportToDevSends, crate::VERSION)) }
            }
        }
    };
    page(&ui, Text::ReportTitle, !problems.is_empty(), main)
}

/// `POST /report`: keeps it and tells the admins.
pub async fn send(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let typed = Typed {
        kind: answer(&answers, "kind").to_string(),
        title: answer(&answers, "title").to_string(),
        body: answer(&answers, "body").to_string(),
        page: reports::tidy_page(answer(&answers, "page")),
    };
    let Some(kind) = Kind::from_key(&typed.kind) else {
        let problems = [Problem {
            field: "kind-problem",
            text: Text::ReportKindMissing,
        }];
        return render(&context, &typed, &problems, false).await;
    };
    let account = who.account_id().get();
    let (title, body, page_from) = (typed.title.clone(), typed.body.clone(), typed.page.clone());
    let kept = context
        .state
        .db
        .call(move |db| {
            reports::create(
                db,
                account,
                &reports::New {
                    kind,
                    title: &title,
                    body: &body,
                    page: &page_from,
                },
                now(),
            )
        })
        .await;
    let refused = match kept {
        Err(error) => return server_error(AuthError::Db(error)),
        Ok(Ok(_)) => return redirect(&[REPORT, "?notice=sent"].concat()),
        Ok(Err(refused)) => refused,
    };
    let problem = match refused {
        Refused::NoTitle => Problem {
            field: "title",
            text: Text::ReportTitleMissing,
        },
        Refused::TitleTooLong => Problem {
            field: "title",
            text: Text::ReportTitleTooLong {
                max: reports::MAX_TITLE,
            },
        },
        Refused::BodyTooLong => Problem {
            field: "body",
            text: Text::ReportBodyTooLong {
                max: reports::MAX_BODY,
            },
        },
        Refused::TooMany => Problem {
            field: "title",
            text: Text::ReportTooMany {
                count: reports::PER_HOUR,
            },
        },
    };
    render(&context, &typed, &[problem], false).await
}

fn kind_words(kind: Kind) -> Text {
    match kind {
        Kind::Problem => Text::ReportKindProblem,
        Kind::Request => Text::ReportKindRequest,
    }
}

fn status_words(status: Status) -> Text {
    match status {
        Status::New => Text::ReportStatusNew,
        Status::Seen => Text::ReportStatusSeen,
        Status::Done => Text::ReportStatusDone,
    }
}

fn replies(ui: &Ui, report: &Report) -> Markup {
    html! {
        @for reply in &report.replies {
            @let when = crate::web::clock::Moment::in_zone(reply.created_at, &ui.time_zone);
            div.report-reply {
                p.message-about {
                    strong { (reply.by.as_deref().unwrap_or("")) }
                    @if reply.by.is_none() { (ui.t(Text::ReportReplyByGone)) }
                    (' ') ("·") (' ') time datetime=(when.machine) { (when.shown) }
                }
                p.message-body { (reply.body) }
            }
        }
    }
}

/// The person's own reports, for their account page (`#reports`).
pub fn yours(ui: &Ui, own: &[Report]) -> Markup {
    html! {
        section.card.part aria-labelledby="reports" {
            h2 #reports { (ui.t(Text::ReportYoursHeading)) }
            @if own.is_empty() {
                p.hint { (ui.t(Text::ReportYoursNone)) (' ') a href=(REPORT) { (ui.t(Text::ReportMakeLink)) } }
            } @else {
                ul.messages {
                    @for report in own {
                        @let when = crate::web::clock::Moment::in_zone(report.created_at, &ui.time_zone);
                        li.message {
                            p.message-about {
                                strong { (report.title) }
                                (' ') ("·") (' ') (ui.t(kind_words(report.kind)))
                                (' ') ("·") (' ') (ui.t(status_words(report.status)))
                                (' ') ("·") (' ') time datetime=(when.machine) { (when.shown) }
                            }
                            @if !report.body.is_empty() {
                                p.message-body { (report.body) }
                            }
                            (replies(ui, report))
                        }
                    }
                }
                p { a href=(REPORT) { (ui.t(Text::ReportMakeLink)) } }
            }
        }
    }
}

/// `GET /admin/reports`: every report, those not done first.
pub async fn admin_show(_who: AdminSession, context: Context) -> Response {
    let found = context
        .state
        .db
        .read(|db| Ok((reports::all(db)?, reports::dev_shown_to(db)?)))
        .await;
    let (all, shown) = match found {
        Ok(found) => found,
        Err(error) => return server_error(AuthError::Db(error)),
    };
    let ui = Ui::current();
    let message = match context.query.get("notice") {
        Some("replied") => Some(Text::ReportRepliedNotice),
        Some("changed") => Some(Text::ReportChangedNotice),
        Some("deleted") => Some(Text::ReportDeletedNotice),
        Some("dev") => Some(Text::ReportDevSavedNotice),
        Some("empty") => Some(Text::ReportReplyMissing),
        _ => None,
    };
    let main = html! {
        (page_head(&ui, &ui.t(Text::AdminReportsTitle), PageHead::lead(ui.t(Text::AdminReportsLead))))
        @if let Some(message) = message {
            (notice(&ui, if message == Text::ReportReplyMissing { NoticeKind::Important } else { NoticeKind::Done }, message))
        }
        @if all.is_empty() {
            (empty_state(&ui, Text::AdminReportsNone, Text::AdminReportsNoneHow, None))
        } @else {
            ul.messages {
                @for report in &all {
                    @let when = crate::web::clock::Moment::in_zone(report.created_at, &ui.time_zone);
                    @let id = report.id.to_string();
                    li.message.message-new[report.status == Status::New] {
                        p.message-about {
                            strong { (report.title) }
                            (' ') ("·") (' ') (ui.t(kind_words(report.kind)))
                            (' ') ("·") (' ') (ui.t(status_words(report.status)))
                        }
                        p.message-who {
                            (report.by) (' ') ("·") (' ') time datetime=(when.machine) { (when.shown) }
                            @if !report.page.is_empty() {
                                (' ') ("·") (' ') code { (report.page) }
                            }
                            (' ') ("·") (' ') (ui.t(Text::ReportVersionWord)) (' ') (report.version)
                        }
                        @if !report.body.is_empty() {
                            p.message-body { (report.body) }
                        }
                        (replies(&ui, report))
                        form method="post" action=(ADMIN_REPORTS_REPLY) novalidate {
                            (hidden_field("id", &id))
                            @let reply_id = ["reply-", id.as_str()].concat();
                            div.field {
                                label.label for=(reply_id) { (ui.t(Text::ReportReplyLabel)) }
                                textarea.text-input id=(reply_id) name="reply" rows="3" maxlength=(reports::MAX_REPLY) {}
                            }
                            (secondary_button(&ui, Text::ReportReplyButton, Some((Text::ForName, &report.title))))
                        }
                        div.message-actions {
                            @for status in Status::ALL {
                                @if status != report.status {
                                    form method="post" action=(ADMIN_REPORTS_STATUS) {
                                        (hidden_field("id", &id))
                                        (hidden_field("status", status.key()))
                                        (secondary_button(&ui, mark_words(status), Some((Text::ForName, &report.title))))
                                    }
                                }
                            }
                            form method="post" action=(ADMIN_REPORTS_DELETE) {
                                (hidden_field("id", &id))
                                (secondary_button(&ui, Text::ReportDeleteButton, Some((Text::ForName, &report.title))))
                            }
                        }
                    }
                }
            }
        }
        section.card.part aria-labelledby="dev-shown" {
            h2 #dev-shown { (ui.t(Text::ReportDevSettingHeading)) }
            form method="post" action=(ADMIN_REPORTS_DEV) {
                (choices(&ui, "shown", Text::ReportDevSettingLegend, &[
                    Choice { value: "everyone", label: Text::ReportDevEveryone },
                    Choice { value: "admins", label: Text::ReportDevAdmins },
                    Choice { value: "nobody", label: Text::ReportDevNobody },
                ], shown.key()))
                (submit_button(&ui, Text::ReportDevSaveButton))
            }
        }
    };
    page(&ui, Text::AdminReportsTitle, false, main)
}

fn mark_words(status: Status) -> Text {
    match status {
        Status::New => Text::ReportMarkNew,
        Status::Seen => Text::ReportMarkSeen,
        Status::Done => Text::ReportMarkDone,
    }
}

fn wanted_id(answers: &crate::web::form::FormAnswers) -> Option<i64> {
    answer(answers, "id").parse().ok()
}

/// `POST /admin/reports/reply`: the reporter sees it in their Alerts.
pub async fn admin_reply(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = wanted_id(&answers) else {
        return redirect(ADMIN_REPORTS);
    };
    let body = answer(&answers, "reply").to_string();
    let admin = who.account_id().get();
    let ui = Ui::current();
    let words = (
        ui.t(Text::ReportRepliedAlert).into_owned(),
        ui.t(Text::ReportDoneAlert).into_owned(),
    );
    let done = context
        .state
        .db
        .call(move |db| reports::reply(db, id, admin, &body, (&words.0, &words.1), now()))
        .await;
    match done {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(true) => redirect(&[ADMIN_REPORTS, "?notice=replied"].concat()),
        Ok(false) => redirect(&[ADMIN_REPORTS, "?notice=empty"].concat()),
    }
}

/// `POST /admin/reports/status`: New, Seen or Done.
pub async fn admin_status(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (Some(id), Some(status)) = (
        wanted_id(&answers),
        Status::from_key(answer(&answers, "status")),
    ) else {
        return redirect(ADMIN_REPORTS);
    };
    let ui = Ui::current();
    let words = (
        ui.t(Text::ReportRepliedAlert).into_owned(),
        ui.t(Text::ReportDoneAlert).into_owned(),
    );
    let done = context
        .state
        .db
        .call(move |db| reports::set_status(db, id, status, (&words.0, &words.1), now()))
        .await;
    match done {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(_) => redirect(&[ADMIN_REPORTS, "?notice=changed"].concat()),
    }
}

/// `POST /admin/reports/delete`: the report and its replies.
pub async fn admin_delete(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = wanted_id(&answers) else {
        return redirect(ADMIN_REPORTS);
    };
    match context
        .state
        .db
        .call(move |db| reports::delete(db, id))
        .await
    {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_REPORTS, "?notice=deleted"].concat()),
    }
}

/// `POST /admin/reports/dev`: who sees Report to Dev.
pub async fn admin_dev(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(shown) = DevShownTo::from_key(answer(&answers, "shown")) else {
        return redirect(ADMIN_REPORTS);
    };
    match context
        .state
        .db
        .call(move |db| reports::set_dev_shown_to(db, shown))
        .await
    {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_REPORTS, "?notice=dev"].concat()),
    }
}
