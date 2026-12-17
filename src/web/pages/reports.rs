//! Report to Admin and Report to Dev (#468). `/report` is for everyone
//! signed in: a form that goes to the admins, and a link to the project's
//! public tracker. Admins read, answer and close reports under Settings,
//! Reports. The words of a report are shown as text, never as markup.

use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{
    AdminSession, AuthError, Event, Session, TwoStepAdminSession, UserSession, record_admin_change,
};
use crate::reports::{
    self, DevShownTo, EntryKind, EntryRefused, Kind, Refused, Report, Status, Viewer,
};
use crate::web::pages::common::{
    ACCOUNT, ADMIN_REPORTS, ADMIN_REPORTS_ASSIGN, ADMIN_REPORTS_DELETE, ADMIN_REPORTS_DEV,
    ADMIN_REPORTS_EMAIL, ADMIN_REPORTS_EMAIL_CLEAR, ADMIN_REPORTS_NOTE, ADMIN_REPORTS_REPLY,
    ADMIN_REPORTS_STATUS, ADMIN_REPORTS_URGENT, REPORT, REPORT_ANSWER, REPORT_EMAIL, REPORT_ONE,
    answer, problem_for, redirect, server_error,
};
use crate::web::pages::common::{
    ADMIN_REPORTS_FORGE_CHOICES, ADMIN_REPORTS_FORGE_CONNECT, ADMIN_REPORTS_FORGE_DISCONNECT,
    ADMIN_REPORTS_FORGE_SEND, ADMIN_REPORTS_KEEP,
};
use crate::web::pages::common::{ADMIN_REPORTS_IMAGE, REPORT_IMAGE};
use crate::web::text::Text;
use crate::web::ui::danger_button;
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
pub async fn show(who: UserSession, context: Context) -> Response {
    let page_from = context.query.get("page").unwrap_or_default().to_string();
    let typed = Typed {
        kind: Kind::Problem.key().to_string(),
        page: reports::tidy_page(&page_from),
        ..Typed::default()
    };
    let sent = context.query.get("notice") == Some("sent");
    render(&context, who.account_id().get(), &typed, &[], sent).await
}

async fn render(
    context: &Context,
    account: i64,
    typed: &Typed,
    problems: &[Problem],
    sent: bool,
) -> Response {
    let own = match context
        .state
        .db
        .read(move |db| reports::own(db, account))
        .await
    {
        Ok(own) => own,
        Err(error) => return server_error(AuthError::Db(error)),
    };
    let admin = is_admin(context);
    let shown = match context.state.db.read(reports::dev_shown_to).await {
        Ok(shown) => shown,
        Err(error) => return server_error(AuthError::Db(error)),
    };
    let mine = {
        context
            .state
            .db
            .read(move |db| {
                Ok((
                    reports::outbox::members_may_choose(db)?,
                    reports::outbox::member_wants(db, account)?,
                    reports::outbox::has_address(db, account)?,
                ))
            })
            .await
    };
    let (may_choose, wants, has_address) = match mine {
        Ok(found) => found,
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
                    Choice { value: "question", label: Text::ReportKindQuestion },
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
        (my_reports(&ui, &own))
        @if may_choose {
            form method="post" action=(REPORT_EMAIL) novalidate {
                (crate::web::settings_rows::group(&ui, "report-email-mine", Text::ReportEmailMineHeading, html! {
                    (crate::web::settings_rows::row(&ui, &crate::web::settings_rows::Row { id: "email_mine", label: Text::ReportEmailMineLabel, hint: Some(if has_address { Text::ReportEmailMineHint } else { Text::ReportEmailMineNoAddress }), problem: None },
                        &crate::web::settings_rows::switch(&ui, "email_mine", wants, !has_address)))
                }))
                @if has_address { (crate::web::settings_rows::save_bar(&ui, Text::ReportEmailSaveButton)) }
            }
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
        return render(&context, who.account_id().get(), &typed, &problems, false).await;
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
                    app: "",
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
    render(&context, account, &typed, &[problem], false).await
}

fn kind_words(kind: Kind) -> Text {
    match kind {
        Kind::Problem => Text::ReportKindProblem,
        Kind::Request => Text::ReportKindRequest,
        Kind::Question => Text::ReportKindQuestion,
    }
}

fn status_words(status: Status) -> Text {
    match status {
        Status::New => Text::ReportStatusNew,
        Status::Open => Text::ReportStatusOpen,
        Status::Waiting => Text::ReportStatusWaiting,
        Status::Done => Text::ReportStatusDone,
        Status::Declined => Text::ReportStatusDeclined,
    }
}

/// A report's pictures, each opening in full size.
fn pictures_block(ui: &Ui, ids: &[i64], base: &str) -> Markup {
    html! {
        @if !ids.is_empty() {
            div.report-pictures {
                @for id in ids {
                    @let address = [base, "?id=", &id.to_string()].concat();
                    a href=(address) { img.report-picture src=(address) alt=(ui.t(Text::ReportPictureAlt)) loading="lazy"; }
                }
            }
        }
    }
}

/// Checks, draws again and keeps a report's picture. Drawing is slow, so it
/// runs on its own thread, between two short database calls: it must never
/// hold the one connection that writes for the whole site.
async fn stored_picture(
    context: &Context,
    id: i64,
    viewer: Viewer,
    sent: Vec<u8>,
) -> Result<Result<i64, reports::images::Refused>, crate::db::DbError> {
    use reports::images;
    if let Err(refused) = context
        .state
        .db
        .read(move |db| images::may_add(db, id, viewer))
        .await?
    {
        return Ok(Err(refused));
    }
    // Only a few pictures are drawn at once; the place is kept until the
    // drawing is over, and given back when `_place` is dropped.
    let Some(_place) = context.state.pictures.hold().await else {
        return Ok(Err(images::Refused::Busy));
    };
    let drawn = match tokio::task::spawn_blocking(move || images::clean(&sent)).await {
        Ok(Ok(drawn)) => drawn,
        Ok(Err(refused)) => return Ok(Err(refused)),
        Err(_) => return Err(crate::db::DbError::Interrupted),
    };
    context
        .state
        .db
        .call(move |db| images::store(db, id, viewer, &drawn, now()))
        .await
}

/// `POST /report/image`: the sender adds a picture to their own report.
pub async fn add_image(who: UserSession, upload: crate::web::Uploaded) -> Response {
    let crate::web::Uploaded {
        context,
        answers,
        file,
        too_big,
    } = upload;
    let Some(id) = wanted_id(&answers) else {
        return redirect(REPORT);
    };
    let back = |notice: &str| {
        redirect(&[REPORT_ONE, "?id=", &id.to_string(), "&notice=", notice].concat())
    };
    if too_big {
        return back("pic_big");
    }
    let Some(file) = file else {
        return back("pic_none");
    };
    let account = who.account_id().get();
    let kept = stored_picture(&context, id, Viewer::Member(account), file.bytes).await;
    use reports::images::Refused;
    match kept {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(Ok(_)) => back("pic_added"),
        Ok(Err(Refused::NotFound)) => axum::http::StatusCode::NOT_FOUND.into_response(),
        Ok(Err(Refused::NotAPicture)) => back("pic_bad"),
        Ok(Err(Refused::TooBig)) => back("pic_big"),
        Ok(Err(Refused::TooLarge)) => back("pic_large"),
        Ok(Err(Refused::TooMany)) => back("pic_many"),
        Ok(Err(Refused::NoRoom)) => back("pic_room"),
        Ok(Err(Refused::Busy)) => back("pic_busy"),
    }
}

fn png_response(bytes: Vec<u8>) -> Response {
    use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
    (
        [
            (CONTENT_TYPE, reports::images::SERVED_AS),
            (CACHE_CONTROL, reports::images::SERVED_CACHE),
            (X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response()
}

async fn show_image(context: &Context, viewer: Viewer) -> Response {
    let Some(id) = context
        .query
        .get("id")
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return axum::http::StatusCode::NOT_FOUND.into_response();
    };
    match context
        .state
        .db
        .read(move |db| reports::images::get(db, id, viewer))
        .await
    {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(Some(bytes)) => png_response(bytes),
        Ok(None) => axum::http::StatusCode::NOT_FOUND.into_response(),
    }
}

/// `GET /report/image?id=`: the sender's own picture; anyone else's is a 404.
pub async fn image(who: UserSession, context: Context) -> Response {
    show_image(&context, Viewer::Member(who.account_id().get())).await
}

/// `GET /admin/reports/image?id=`.
pub async fn admin_image(who: AdminSession, context: Context) -> Response {
    show_image(&context, Viewer::Admin(who.account_id().get())).await
}

fn replies(ui: &Ui, report: &Report, as_member: bool) -> Markup {
    html! {
        @for reply in &report.replies {
            @let when = crate::web::clock::Moment::in_zone(reply.created_at, &ui.time_zone);
            div.report-reply {
                p.message-about {
                    @if reply.note { strong { (ui.t(Text::ReportNoteTag)) } (' ') ("·") (' ') }
                    @if as_member && reply.from_member {
                        strong { (ui.t(Text::ReportYouWrote)) }
                    } @else {
                        strong { (reply.by.as_deref().unwrap_or("")) }
                        @if reply.by.is_none() { (ui.t(Text::ReportReplyByGone)) }
                    }
                    (' ') ("·") (' ') time datetime=(when.machine) { (when.shown) }
                }
                p.message-body { (reply.body) }
            }
        }
    }
}

/// The member's list under the form: each report with its state, opening
/// its own page.
fn my_reports(ui: &Ui, own: &[Report]) -> Markup {
    html! {
        section.card.part aria-labelledby="my-reports" {
            h2 #my-reports { (ui.t(Text::ReportMyHeading)) }
            @if own.is_empty() {
                p.hint { (ui.t(Text::ReportYoursNone)) }
            } @else {
                ul.messages {
                    @for report in own {
                        @let when = crate::web::clock::Moment::in_zone(report.updated_at, &ui.time_zone);
                        li.message.message-new[report.status == Status::Waiting] {
                            p.message-about {
                                a href=(report_link(report.id)) { strong { (report.title) } }
                                (' ') ("·") (' ') (ui.t(status_words(report.status)))
                                (' ') ("·") (' ') time datetime=(when.machine) { (when.shown) }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn report_link(id: i64) -> String {
    [REPORT_ONE, "?id=", &id.to_string()].concat()
}

/// `GET /reports/one?id=`: one of the member's own reports and its thread.
/// Someone else's number, or one that doesn't exist, is the same 404.
pub async fn one(who: UserSession, context: Context) -> Response {
    let Some(id) = context
        .query
        .get("id")
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return redirect(REPORT);
    };
    let account = who.account_id().get();
    let found = context
        .state
        .db
        .read(move |db| reports::one(db, id, Viewer::Member(account)))
        .await;
    let report = match found {
        Err(error) => return server_error(AuthError::Db(error)),
        Ok(None) => return axum::http::StatusCode::NOT_FOUND.into_response(),
        Ok(Some(report)) => report,
    };
    let ui = Ui::current();
    let message = match context.query.get("notice") {
        Some("sent") => Some((NoticeKind::Done, Text::ReportAnswerSent)),
        Some("empty") => Some((NoticeKind::Important, Text::ReportAnswerMissing)),
        Some("many") => Some((NoticeKind::Important, Text::ReportAnswerTooMany)),
        Some("pic_added") => Some((NoticeKind::Done, Text::ReportPictureAdded)),
        Some("pic_none") => Some((NoticeKind::Important, Text::ReportPictureNone)),
        Some("pic_bad") => Some((NoticeKind::Important, Text::ReportPictureNotAPicture)),
        Some("pic_big") => Some((NoticeKind::Important, Text::ReportPictureTooBig)),
        Some("pic_large") => Some((NoticeKind::Important, Text::ReportPictureTooLarge)),
        Some("pic_many") => Some((NoticeKind::Important, Text::ReportPictureTooMany)),
        Some("pic_busy") => Some((NoticeKind::Important, Text::ReportPictureBusy)),
        Some("pic_room") => Some((NoticeKind::Important, Text::ReportPictureNoRoom)),
        _ => None,
    };
    let pictures = context
        .state
        .db
        .read(move |db| reports::images::ids(db, id))
        .await
        .unwrap_or_default();
    let when = crate::web::clock::Moment::in_zone(report.created_at, &ui.time_zone);
    let main = html! {
        (page_head(&ui, &report.title, PageHead::lead(html! {
            (ui.t(kind_words(report.kind))) (' ') ("·") (' ') (ui.t(status_words(report.status)))
        })))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        div.report-reply {
            p.message-about {
                strong { (ui.t(Text::ReportYouWrote)) }
                (' ') ("·") (' ') time datetime=(when.machine) { (when.shown) }
            }
            @if !report.body.is_empty() {
                p.message-body { (report.body) }
            }
        }
        (pictures_block(&ui, &pictures, REPORT_IMAGE))
        @if pictures.len() < reports::images::MAX_PER_REPORT {
            form method="post" action=(REPORT_IMAGE) enctype="multipart/form-data" novalidate {
                (hidden_field("id", &report.id.to_string()))
                div.field {
                    label.label for="picture" { (ui.t(Text::ReportPictureLabel)) }
                    p.hint { (ui.t(Text::ReportPictureHint)) }
                    input.text-input #picture type="file" name="picture" accept="image/png,image/jpeg,image/webp";
                }
                (submit_button(&ui, Text::ReportPictureButton))
            }
        }
        (replies(&ui, &report, true))
        form method="post" action=(REPORT_ANSWER) novalidate {
            (hidden_field("id", &report.id.to_string()))
            div.field {
                label.label for="answer" { (ui.t(Text::ReportAnswerLabel)) }
                textarea.text-input #answer name="answer" rows="4" maxlength=(reports::MAX_REPLY) {}
            }
            (submit_button(&ui, Text::ReportAnswerButton))
        }
        p { a href=(REPORT) { (ui.t(Text::ReportOneBack)) } }
    };
    page(&ui, Text::ReportTitle, false, main)
}

/// `POST /reports/reply`: the member answers their own report.
pub async fn answer_report(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = wanted_id(&answers) else {
        return redirect(REPORT);
    };
    let body = answer(&answers, "answer").to_string();
    let account = who.account_id().get();
    let done = context
        .state
        .db
        .call(move |db| {
            reports::add_entry(
                db,
                id,
                Viewer::Member(account),
                EntryKind::Reply,
                &body,
                false,
                "",
                now(),
            )
        })
        .await;
    let back = |notice: &str| {
        redirect(&[REPORT_ONE, "?id=", &id.to_string(), "&notice=", notice].concat())
    };
    match done {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(Ok(())) => back("sent"),
        Ok(Err(EntryRefused::NotFound | EntryRefused::NotAllowed)) => {
            axum::http::StatusCode::NOT_FOUND.into_response()
        }
        Ok(Err(EntryRefused::TooMany)) => back("many"),
        Ok(Err(EntryRefused::Empty | EntryRefused::TooLong)) => back("empty"),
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
                            (replies(ui, report, true))
                        }
                    }
                }
                p { a href=(REPORT) { (ui.t(Text::ReportMakeLink)) } }
            }
        }
    }
}

/// `GET /admin/reports`: every report, those not done first.
pub async fn admin_show(who: AdminSession, context: Context) -> Response {
    let me = who.account_id().get();
    let show = reports::inbox::Show::from_key(context.query.get("show").unwrap_or(""));
    let search: String = context
        .query
        .get("q")
        .unwrap_or("")
        .chars()
        .take(100)
        .collect();
    let typed = search.clone();
    let found = context
        .state
        .db
        .read(move |db| {
            Ok((
                reports::inbox::list(db, show, &typed, me)?,
                reports::dev_shown_to(db)?,
                reports::admins(db)?,
                (
                    reports::outbox::email_admins(db)?,
                    reports::outbox::members_may_choose(db)?,
                    reports::outbox::given_up(db)?,
                ),
                (
                    reports::forge::connection(db)?,
                    reports::forge::all_links(db)?,
                    reports::images::all_ids(db)?,
                ),
                (
                    reports::inbox::counts(db, me)?,
                    reports::inbox::keep_for(db)?,
                ),
            ))
        })
        .await;
    let (
        all,
        shown,
        admins,
        (email_admins, email_members, gave_up),
        (forge, links, picture_ids),
        (counts, keep),
    ) = match found {
        Ok(found) => found,
        Err(error) => return server_error(AuthError::Db(error)),
    };
    let owner = crate::web::pages::common::is_owner(&context, who.account_id()).await;
    let ui = Ui::current();
    let message = match context.query.get("notice") {
        Some("replied") => Some(Text::ReportRepliedNotice),
        Some("changed") => Some(Text::ReportChangedNotice),
        Some("deleted") => Some(Text::ReportDeletedNotice),
        Some("dev") => Some(Text::ReportDevSavedNotice),
        Some("keep") => Some(Text::ReportKeepSavedNotice),
        Some("email") => Some(Text::ReportEmailSavedNotice),
        Some("forge_connected") => Some(Text::ReportForgeNoticeConnected),
        Some("forge_off") => Some(Text::ReportForgeNoticeDisconnected),
        Some("forge_saved") => Some(Text::ReportForgeNoticeSaved),
        Some("forge_sent") => Some(Text::ReportForgeNoticeSent),
        Some("forge_auto_refused") => Some(Text::ReportForgeNoticeAutoRefused),
        Some("forge_bad_address") => Some(Text::ReportForgeNoticeBadAddress),
        Some("forge_needs_https") => Some(Text::ReportForgeNoticeNeedsHttps),
        Some("forge_unreachable") => Some(Text::ReportForgeNoticeUnreachable),
        Some("forge_refused") => Some(Text::ReportForgeNoticeRefused),
        Some("forge_bad_answer") => Some(Text::ReportForgeNoticeBadAnswer),
        Some("forge_not_connected") => Some(Text::ReportForgeNoticeNotConnected),
        Some("empty") => Some(Text::ReportReplyMissing),
        _ => None,
    };
    let main = html! {
        (page_head(&ui, &ui.t(Text::AdminReportsTitle), PageHead::lead(ui.t(Text::AdminReportsLead))))
        @if let Some(message) = message {
            (notice(&ui, if message == Text::ReportReplyMissing || matches!(message, Text::ReportForgeNoticeAutoRefused | Text::ReportForgeNoticeBadAddress | Text::ReportForgeNoticeNeedsHttps | Text::ReportForgeNoticeUnreachable | Text::ReportForgeNoticeRefused | Text::ReportForgeNoticeBadAnswer | Text::ReportForgeNoticeNotConnected) { NoticeKind::Important } else { NoticeKind::Done }, message))
        }
        @if counts.all == 0 {
            (empty_state(&ui, Text::AdminReportsNone, Text::AdminReportsNoneHow, None))
        } @else {
            (inbox_bar(&ui, show, &search, &counts))
            @if all.is_empty() {
                p { (ui.t(Text::ReportInboxNoMatch)) }
            }
            ul.messages {
                @for report in &all {
                    @let when = crate::web::clock::Moment::in_zone(report.created_at, &ui.time_zone);
                    @let id = report.id.to_string();
                    li.message.message-new[report.status == Status::New] {
                        p.message-about {
                            @if report.urgent { strong { (ui.t(Text::ReportUrgent)) } (' ') ("·") (' ') }
                            strong { (report.title) }
                            (' ') ("·") (' ') (ui.t(kind_words(report.kind)))
                            (' ') ("·") (' ') (ui.t(status_words(report.status)))
                            @if let Some(name) = &report.assigned_to {
                                (' ') ("·") (' ') (ui.t(Text::ReportAssignedTo)) (' ') (name)
                            }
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
                        (replies(&ui, report, false))
                        form method="post" action=(ADMIN_REPORTS_REPLY) novalidate {
                            (hidden_field("id", &id))
                            @let reply_id = ["reply-", id.as_str()].concat();
                            div.field {
                                label.label for=(reply_id) { (ui.t(Text::ReportReplyLabel)) }
                                textarea.text-input id=(reply_id) name="reply" rows="3" maxlength=(reports::MAX_REPLY) {}
                            }
                            label.checkbox-line {
                                input type="checkbox" name="needs_answer" value="1";
                                (' ') (ui.t(Text::ReportNeedsAnswer))
                            }
                            (secondary_button(&ui, Text::ReportReplyButton, Some((Text::ForName, &report.title))))
                        }
                        form method="post" action=(ADMIN_REPORTS_NOTE) novalidate {
                            (hidden_field("id", &id))
                            @let note_id = ["note-", id.as_str()].concat();
                            div.field {
                                label.label for=(note_id) { (ui.t(Text::ReportNoteLabel)) }
                                p.hint { (ui.t(Text::ReportNoteHint)) }
                                textarea.text-input id=(note_id) name="note" rows="2" maxlength=(reports::MAX_REPLY) {}
                            }
                            (secondary_button(&ui, Text::ReportNoteButton, Some((Text::ForName, &report.title))))
                        }
                        form method="post" action=(ADMIN_REPORTS_ASSIGN) {
                            (hidden_field("id", &id))
                            @let assign_id = ["assign-", id.as_str()].concat();
                            label.label for=(assign_id) { (ui.t(Text::ReportAssignLabel)) }
                            select.text-input id=(assign_id) name="to" {
                                option value="" selected[report.assigned_to.is_none()] { (ui.t(Text::ReportAssignNobody)) }
                                @for (admin_id, name) in &admins {
                                    option value=(admin_id) selected[report.assigned_to.as_ref() == Some(name)] { (name) }
                                }
                            }
                            (secondary_button(&ui, Text::ReportAssignButton, Some((Text::ForName, &report.title))))
                        }
                        form method="post" action=(ADMIN_REPORTS_URGENT) {
                            (hidden_field("id", &id))
                            (hidden_field("urgent", if report.urgent { "0" } else { "1" }))
                            (secondary_button(&ui, Text::ReportUrgentMark, Some((Text::ForName, &report.title))))
                        }
                        @if let Some(ids) = picture_ids.get(&report.id) {
                            (pictures_block(&ui, ids, ADMIN_REPORTS_IMAGE))
                        }
                        @if let Some((number, address, state)) = links.get(&report.id) {
                            p.message-who {
                                @if state == "gone" { (ui.t(Text::ReportForgeIssueGone)) }
                                @else if address.starts_with("http") { a href=(address) { (ui.t(Text::ReportForgeIssueLink { number: *number })) } }
                                @else { (ui.t(Text::ReportForgeIssueLink { number: *number })) }
                            }
                        } @else if forge.is_some() {
                            p { a.button.button-secondary href=(reports::forge::preview_address(report.id)) { (ui.t(Text::ReportForgeSendButton)) } }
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
                            a.button.button-secondary href=(reports::inbox::delete_ask_address(report.id)) {
                                (ui.t(Text::ReportDeleteButton))
                                span.visually-hidden { (' ') (ui.t(Text::ForName)) (' ') (report.title) }
                            }
                        }
                    }
                }
            }
        }
        (email_section(&ui, email_admins, email_members, gave_up))
        (keep_section(&ui, keep))
        (forge_section(&ui, forge.as_ref(), owner))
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

/// Settings, Reports: email (#518 task 4).
fn email_section(ui: &Ui, admins: bool, members: bool, gave_up: i64) -> Markup {
    use crate::web::settings_rows::{Row, group, row, save_bar, switch};
    html! {
        @if gave_up > 0 {
            (notice(ui, NoticeKind::Important, Text::ReportEmailGaveUp { count: gave_up }))
            form method="post" action=(ADMIN_REPORTS_EMAIL_CLEAR) {
                (secondary_button(ui, Text::ReportEmailGaveUpClear, None))
            }
        }
        form method="post" action=(ADMIN_REPORTS_EMAIL) novalidate {
            (group(ui, "report-email", Text::ReportEmailHeading, html! {
                (row(ui, &Row { id: "email_admins", label: Text::ReportEmailAdminsLabel, hint: Some(Text::ReportEmailAdminsHint), problem: None },
                    &switch(ui, "email_admins", admins, false)))
                (row(ui, &Row { id: "email_members", label: Text::ReportEmailMembersLabel, hint: Some(Text::ReportEmailMembersHint), problem: None },
                    &switch(ui, "email_members", members, false)))
            }))
            (save_bar(ui, Text::ReportEmailSaveButton))
        }
    }
}

fn show_words(show: reports::inbox::Show) -> Text {
    use reports::inbox::Show;
    match show {
        Show::Open => Text::ReportInboxShowOpen,
        Show::Mine => Text::ReportInboxShowMine,
        Show::Waiting => Text::ReportInboxShowWaiting,
        Show::Done => Text::ReportInboxShowDone,
        Show::All => Text::ReportInboxShowAll,
    }
}

/// The lists (with how many each holds) and the search.
fn inbox_bar(
    ui: &Ui,
    show: reports::inbox::Show,
    search: &str,
    counts: &reports::inbox::Counts,
) -> Markup {
    html! {
        nav.view-switch aria-label=(ui.t(Text::AdminReportsTitle)) {
            @for each in reports::inbox::Show::ALL {
                @if each == show {
                    strong aria-current="true" { (ui.t(show_words(each))) (' ') span.count { (counts.of(each)) } }
                } @else {
                    a href=(reports::inbox::address(each, search)) { (ui.t(show_words(each))) (' ') span.count { (counts.of(each)) } }
                }
            }
        }
        form.cal-bar method="get" action=(ADMIN_REPORTS) role="search" {
            (hidden_field("show", show.key()))
            label for="report-search" { (ui.t(Text::ReportInboxSearchLabel)) }
            (' ')
            input.text-input #report-search type="search" name="q" value=(search) maxlength="100";
            (' ')
            (secondary_button(ui, Text::ReportInboxSearchButton, None))
        }
    }
}

/// Settings, Reports: how long finished reports are kept.
fn keep_section(ui: &Ui, keep: reports::inbox::KeepFor) -> Markup {
    use reports::inbox::KeepFor;
    html! {
        section.card.part aria-labelledby="report-keep" {
            h2 #report-keep { (ui.t(Text::ReportKeepHeading)) }
            form method="post" action=(ADMIN_REPORTS_KEEP) {
                (choices(ui, "keep", Text::ReportKeepLabel, &[
                    Choice { value: KeepFor::Always.key(), label: Text::ReportKeepNever },
                    Choice { value: KeepFor::Days90.key(), label: Text::ReportKeepDays90 },
                    Choice { value: KeepFor::Year.key(), label: Text::ReportKeepYear },
                ], keep.key()))
                p.hint { (ui.t(Text::ReportKeepHint)) }
                (submit_button(ui, Text::ReportKeepSave))
            }
        }
    }
}

/// `POST /admin/reports/keep`.
pub async fn admin_keep(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let keep = reports::inbox::KeepFor::from_key(answer(&answers, "keep"));
    let admin = who.as_admin();
    let from = context.from;
    let at = now();
    match context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let before = reports::inbox::keep_for(&transaction)?;
            reports::inbox::set_keep_for(&transaction, keep)?;
            // Choosing a time deletes old finished reports for good, so who
            // chose it is written down.
            record_admin_change(
                &transaction,
                at,
                &admin,
                Event::SettingChanged,
                "reports:keep",
                Some((before.key(), keep.key())),
                from,
            )?;
            transaction.commit()
        })
        .await
    {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_REPORTS, "?notice=keep#report-keep"].concat()),
    }
}

/// `GET /admin/reports/delete-ask?id=`: asks before a report is deleted.
pub async fn admin_delete_ask(who: AdminSession, context: Context) -> Response {
    let Some(id) = context
        .query
        .get("id")
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return redirect(ADMIN_REPORTS);
    };
    let found = context
        .state
        .db
        .read(move |db| reports::one(db, id, Viewer::Admin(who.account_id().get())))
        .await;
    let report = match found {
        Err(error) => return server_error(AuthError::Db(error)),
        Ok(None) => return redirect(ADMIN_REPORTS),
        Ok(Some(report)) => report,
    };
    let ui = Ui::current();
    let main = html! {
        (page_head(&ui, &ui.t(Text::ReportDeleteAsk), PageHead::lead(ui.t(Text::ReportDeleteAskWarning))))
        p { strong { (report.title) } }
        form method="post" action=(ADMIN_REPORTS_DELETE) {
            (hidden_field("id", &id.to_string()))
            (danger_button(&ui, Text::ReportDeleteConfirm))
        }
        p { a href=(ADMIN_REPORTS) { (ui.t(Text::ReportDeleteKeep)) } }
    };
    page(&ui, Text::ReportDeleteAsk, false, main)
}

/// Settings, Reports: Forgejo (#518 task 5).
fn forge_section(ui: &Ui, forge: Option<&reports::forge::Setup>, owner: bool) -> Markup {
    use crate::web::settings_rows::{Row, group, row, save_bar, switch};
    html! {
        section.card.part aria-labelledby="report-forge" {
            h2 #report-forge { (ui.t(Text::ReportForgeHeading)) }
            @match forge {
                None => {
                    p { (ui.t(Text::ReportForgeNotConnected)) }
                    @if owner {
                        form method="post" action=(ADMIN_REPORTS_FORGE_CONNECT) novalidate {
                            (text_field(ui, &TextField { name: "repository", label: Text::ReportForgeRepoLabel, hint: Some(Text::ReportForgeRepoHint), value: "", problem: None, autocomplete: "off", input: InputKind::Text }))
                            (text_field(ui, &TextField { name: "token", label: Text::ReportForgeTokenLabel, hint: Some(Text::ReportForgeTokenHint), value: "", problem: None, autocomplete: "off", input: InputKind::Password }))
                            (submit_button(ui, Text::ReportForgeConnectButton))
                        }
                    } @else {
                        p.hint { (ui.t(Text::ReportForgeOwnerOnly)) }
                    }
                }
                Some(forge) => {
                    p { (ui.t(if forge.is_private == Some(true) { Text::ReportForgeConnectedPrivate } else { Text::ReportForgeConnectedPublic })) (' ') code { (forge.repository.shown()) } }
                    @if owner {
                        form method="post" action=(ADMIN_REPORTS_FORGE_CHOICES) novalidate {
                            (choices(ui, "automatic", Text::ReportForgeAutoLabel, &[
                                Choice { value: "off", label: Text::ReportForgeAutoOff },
                                Choice { value: "problems", label: Text::ReportForgeAutoProblems },
                                Choice { value: "all", label: Text::ReportForgeAutoAll },
                            ], forge.automatic.key()))
                            @if forge.is_private != Some(true) { p.hint { (ui.t(Text::ReportForgeAutoPublicHint)) } }
                            (group(ui, "forge-name", Text::ReportForgeHeading, html! {
                                (row(ui, &Row { id: "include_name", label: Text::ReportForgeNameLabel, hint: None, problem: None },
                                    &switch(ui, "include_name", forge.include_name, false)))
                            }))
                            (save_bar(ui, Text::ReportForgeSaveButton))
                        }
                        form method="post" action=(ADMIN_REPORTS_FORGE_DISCONNECT) {
                            (secondary_button(ui, Text::ReportForgeDisconnectButton, None))
                        }
                    } @else {
                        p.hint { (ui.t(Text::ReportForgeOwnerOnly)) }
                    }
                }
            }
        }
    }
}

fn forge_notice(problem: &reports::forge::Problem) -> &'static str {
    use reports::forge::Problem;
    match problem {
        Problem::NotConnected => "forge_not_connected",
        Problem::BadAddress => "forge_bad_address",
        Problem::NeedsHttps => "forge_needs_https",
        Problem::Unreachable => "forge_unreachable",
        Problem::Refused(_) => "forge_refused",
        Problem::BadAnswer => "forge_bad_answer",
    }
}

fn back_with(word: &str) -> Response {
    redirect(&[ADMIN_REPORTS, "?notice=", word, "#report-forge"].concat())
}

/// `POST /admin/reports/forge/connect`: the Admin only, with two-step.
pub async fn forge_connect(who: crate::auth::TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if !crate::web::pages::common::is_owner(&context, who.account_id()).await {
        return back_with("forge_not_connected");
    }
    let repository = match reports::forge::parse_repository(answer(&answers, "repository")) {
        Ok(repository) => repository,
        Err(problem) => return back_with(forge_notice(&problem)),
    };
    let secret = answer(&answers, "token").trim().to_string();
    if secret.is_empty() {
        return back_with("forge_refused");
    }
    let private = match reports::forge::check(&repository, &secret).await {
        Ok(private) => private,
        Err(problem) => return back_with(forge_notice(&problem)),
    };
    let sealer = context.state.auth.git_sealer();
    let admin = who.account_id().get();
    let saved = context
        .state
        .db
        .call(move |db| {
            reports::forge::connect(db, &sealer, &repository, &secret, private, admin, now())
        })
        .await;
    match saved {
        Ok(true) => back_with("forge_connected"),
        Ok(false) => back_with("forge_bad_answer"),
        Err(error) => server_error(AuthError::Db(error)),
    }
}

/// `POST /admin/reports/forge/choices`: automatic and the sender's name.
pub async fn forge_choices(who: crate::auth::TwoStepAdminSession, posted: Posted) -> Response {
    use crate::web::settings_rows::switch_value;
    let Posted { context, answers } = posted;
    if !crate::web::pages::common::is_owner(&context, who.account_id()).await {
        return back_with("forge_not_connected");
    }
    let automatic = reports::forge::Auto::from_key(answer(&answers, "automatic"))
        .unwrap_or(reports::forge::Auto::Off);
    let include_name = switch_value(&answers, "include_name").unwrap_or(false);
    match context
        .state
        .db
        .call(move |db| reports::forge::set_choices(db, automatic, include_name))
        .await
    {
        Ok(true) => back_with("forge_saved"),
        Ok(false) => back_with("forge_auto_refused"),
        Err(error) => server_error(AuthError::Db(error)),
    }
}

/// `POST /admin/reports/forge/disconnect`.
pub async fn forge_disconnect(who: crate::auth::TwoStepAdminSession, posted: Posted) -> Response {
    if !crate::web::pages::common::is_owner(&posted.context, who.account_id()).await {
        return back_with("forge_not_connected");
    }
    match posted
        .context
        .state
        .db
        .call(|db| reports::forge::disconnect(db))
        .await
    {
        Ok(()) => back_with("forge_off"),
        Err(error) => server_error(AuthError::Db(error)),
    }
}

async fn full_report_link(state: &crate::web::AppState, id: i64) -> String {
    super::email_links::full_link(state, &reports::outbox::member_path(id))
        .await
        .unwrap_or_default()
}

/// `GET /admin/reports/forge/preview?id=`: exactly what will be posted.
pub async fn forge_preview(_who: AdminSession, context: Context) -> Response {
    let Some(id) = context
        .query
        .get("id")
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return redirect(ADMIN_REPORTS);
    };
    let link = full_report_link(&context.state, id).await;
    let sealer = context.state.auth.git_sealer();
    let issue = context
        .state
        .db
        .call(move |db| reports::forge::preview(db, &sealer, id, &link, now()))
        .await;
    let issue = match issue {
        Ok(Some(issue)) => issue,
        Ok(None) => return back_with("forge_not_connected"),
        Err(error) => return server_error(AuthError::Db(error)),
    };
    let ui = Ui::current();
    let main = html! {
        (page_head(&ui, &ui.t(Text::ReportForgePreviewTitle), PageHead::lead(ui.t(Text::ReportForgePreviewIntro))))
        h2 { (ui.t(Text::ReportForgePreviewIssueTitle)) }
        p { (issue.title) }
        h2 { (ui.t(Text::ReportForgePreviewIssueBody)) }
        pre { (issue.body) }
        form method="post" action=(ADMIN_REPORTS_FORGE_SEND) {
            (hidden_field("id", &id.to_string()))
            (submit_button(&ui, Text::ReportForgeConfirmButton))
        }
    };
    page(&ui, Text::ReportForgePreviewTitle, false, main)
}

/// `POST /admin/reports/forge/send`: makes the issue and links it.
pub async fn forge_send(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = wanted_id(&answers) else {
        return redirect(ADMIN_REPORTS);
    };
    let link = full_report_link(&context.state, id).await;
    let sealer = context.state.auth.git_sealer();
    match reports::forge::send(&context.state.db, &sealer, id, &link, now()).await {
        Ok(_) => back_with("forge_sent"),
        Err(problem) => back_with(forge_notice(&problem)),
    }
}

/// Every five minutes: send what should go to Forgejo by itself, and keep
/// issues and reports in step.
pub async fn keep_forge(state: crate::web::AppState) {
    let mut every = tokio::time::interval(std::time::Duration::from_secs(300));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let base = super::email_links::full_link(&state, &reports::outbox::member_path(0))
            .await
            .map(|link| link.trim_end_matches('0').to_string())
            .unwrap_or_default();
        let link_for = move |id: i64| {
            if base.is_empty() {
                String::new()
            } else {
                format!("{base}{id}")
            }
        };
        reports::forge::tick(&state.db, &state.auth.git_sealer(), now(), &link_for).await;
    }
}

/// `POST /admin/reports/email`.
pub async fn admin_email(_who: AdminSession, posted: Posted) -> Response {
    use crate::web::settings_rows::switch_value;
    let Posted { context, answers } = posted;
    let admins = switch_value(&answers, "email_admins");
    let members = switch_value(&answers, "email_members");
    match context
        .state
        .db
        .call(move |db| {
            let now_admins = reports::outbox::email_admins(db)?;
            let now_members = reports::outbox::members_may_choose(db)?;
            reports::outbox::save_settings(
                db,
                admins.unwrap_or(now_admins),
                members.unwrap_or(now_members),
            )
        })
        .await
    {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_REPORTS, "?notice=email"].concat()),
    }
}

/// `POST /admin/reports/email-clear`: the "couldn't be sent" note is seen.
pub async fn admin_email_clear(_who: AdminSession, posted: Posted) -> Response {
    match posted
        .context
        .state
        .db
        .call(|db| reports::outbox::forget_given_up(db))
        .await
    {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(()) => redirect(ADMIN_REPORTS),
    }
}

/// `POST /report/email`: a member's own tick.
pub async fn member_email(who: UserSession, posted: Posted) -> Response {
    use crate::web::settings_rows::switch_value;
    let Posted { context, answers } = posted;
    let account = who.account_id().get();
    if let Some(wanted) = switch_value(&answers, "email_mine")
        && let Err(error) = context
            .state
            .db
            .call(move |db| reports::outbox::set_member_wants(db, account, wanted))
            .await
    {
        return server_error(AuthError::Db(error));
    }
    redirect(&[REPORT, "?notice=email"].concat())
}

fn mark_words(status: Status) -> Text {
    match status {
        Status::New => Text::ReportMarkNew,
        Status::Open => Text::ReportMarkOpen,
        Status::Waiting => Text::ReportMarkWaiting,
        Status::Done => Text::ReportMarkDone,
        Status::Declined => Text::ReportMarkDeclined,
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
    let needs_answer = answer(&answers, "needs_answer") == "1";
    let admin = who.account_id().get();
    let words = Ui::current().t(Text::ReportRepliedAlert).into_owned();
    let done = context
        .state
        .db
        .call(move |db| {
            reports::add_entry(
                db,
                id,
                Viewer::Admin(admin),
                EntryKind::Reply,
                &body,
                needs_answer,
                &words,
                now(),
            )
        })
        .await;
    match done {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(Ok(())) => redirect(&[ADMIN_REPORTS, "?notice=replied"].concat()),
        Ok(Err(_)) => redirect(&[ADMIN_REPORTS, "?notice=empty"].concat()),
    }
}

/// `POST /admin/reports/note`: a team note, never shown to the member.
pub async fn admin_note(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = wanted_id(&answers) else {
        return redirect(ADMIN_REPORTS);
    };
    let body = answer(&answers, "note").to_string();
    let admin = who.account_id().get();
    let done = context
        .state
        .db
        .call(move |db| {
            reports::add_entry(
                db,
                id,
                Viewer::Admin(admin),
                EntryKind::Note,
                &body,
                false,
                "",
                now(),
            )
        })
        .await;
    match done {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(Ok(())) => redirect(&[ADMIN_REPORTS, "?notice=changed"].concat()),
        Ok(Err(_)) => redirect(&[ADMIN_REPORTS, "?notice=empty"].concat()),
    }
}

/// `POST /admin/reports/assign`: hands it to an admin (never a member).
pub async fn admin_assign(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = wanted_id(&answers) else {
        return redirect(ADMIN_REPORTS);
    };
    let to = answer(&answers, "to").parse::<i64>().ok();
    match context
        .state
        .db
        .call(move |db| reports::assign(db, id, to, now()))
        .await
    {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(_) => redirect(&[ADMIN_REPORTS, "?notice=changed"].concat()),
    }
}

/// `POST /admin/reports/urgent`: the mark, on or off.
pub async fn admin_urgent(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = wanted_id(&answers) else {
        return redirect(ADMIN_REPORTS);
    };
    let urgent = answer(&answers, "urgent") == "1";
    match context
        .state
        .db
        .call(move |db| reports::set_urgent(db, id, urgent))
        .await
    {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(_) => redirect(&[ADMIN_REPORTS, "?notice=changed"].concat()),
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

/// Sends the report emails that are waiting, every minute (#518 task 4). A
/// failure is kept for a later try; the report itself is already saved.
pub async fn keep_sending(state: crate::web::AppState) {
    let mut every = tokio::time::interval(std::time::Duration::from_secs(60));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let _ = send_waiting(&state).await;
    }
}

/// One round of [`keep_sending`]. Gives how many were sent.
pub async fn send_waiting(state: &crate::web::AppState) -> Result<usize, crate::db::DbError> {
    let at = now();
    let ready = state
        .db
        .call(move |db| reports::outbox::due(db, at, 50))
        .await?;
    if ready.is_empty() {
        return Ok(0);
    }
    let mut sent = 0;
    for message in ready {
        let path = if message.for_member {
            reports::outbox::member_path(message.report)
        } else {
            ADMIN_REPORTS.to_string()
        };
        let link = super::email_links::full_link(state, &path)
            .await
            .unwrap_or(path);
        let (subject, body) = reports::outbox::text(&message, &link);
        let delivered = match crate::mail::Message::new(&message.to, &subject, &body) {
            Ok(mail) => state.mail.send(mail, now()).await.is_ok(),
            Err(_) => false,
        };
        let id = message.id;
        let _ = state
            .db
            .call(move |db| {
                if delivered {
                    reports::outbox::sent(db, id)
                } else {
                    reports::outbox::failed(db, id, now())
                }
            })
            .await;
        if delivered {
            sent += 1;
        }
    }
    Ok(sent)
}
