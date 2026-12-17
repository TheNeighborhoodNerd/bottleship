//! Invites in the admin backend (f47, roadmap steps 15 and 20): make one (a
//! link, a QR code, a short code, optionally emailed), see the ones waiting
//! to be used and who joined with the ones that ended, and cancel one. The
//! person who opens the link uses the join page ([`super::join`]).

use crate::web::confirm::Confirmed;
use axum::response::Response;
use maud::html;

use crate::auth::{
    ACCESS_DAYS_MAX, AdminSession, GroupId, INVITE_DAYS_DEFAULT, INVITE_DAYS_MAX,
    INVITE_USES_DEFAULT, INVITE_USES_MAX, InviteEnd, InviteId, NewInvite, NewInviteOutcome,
    invite_code_shown,
};
use crate::mail::Message;
use crate::web::clock::Moment;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_users::{group_boxes, ticked_groups};
use crate::web::pages::common::{
    ADMIN_INVITES, ADMIN_INVITES_CANCEL, ADMIN_USERS, JOIN, answer, button_with_value, redirect,
    server_error, site_url,
};
use crate::web::pages::email_links::full_link;
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, checkboxes, field_problem, notice, page,
    problem_list, qr_code, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// What the make form holds: the defaults, or what was sent last time.
struct MakeForm {
    days: u8,
    uses: String,
    /// What "Access lasts" was set to: `none`, a number of days from the
    /// list, or `custom`.
    access: String,
    /// The number typed when `access` is `custom`.
    access_custom: String,
    email: String,
    groups: Vec<GroupId>,
}

/// The ready-made lengths of access, in days (the list stops at a year; a
/// typed number may go to [`ACCESS_DAYS_MAX`]).
const ACCESS_CHOICES: [u16; 4] = [7, 30, 90, 365];

/// Reads the "Access lasts" choice: `Ok(None)` for no end, `Err` for a
/// number outside 1 to [`ACCESS_DAYS_MAX`] or text that is not a number.
fn access_from(choice: &str, custom: &str) -> Result<Option<u16>, ()> {
    match choice {
        "" | "none" => Ok(None),
        "custom" => custom
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|days| (1..=ACCESS_DAYS_MAX).contains(days))
            .map(Some)
            .ok_or(()),
        listed => listed
            .parse::<u16>()
            .ok()
            .filter(|days| ACCESS_CHOICES.contains(days))
            .map(Some)
            .ok_or(()),
    }
}

impl MakeForm {
    fn new() -> Self {
        Self {
            days: INVITE_DAYS_DEFAULT,
            uses: INVITE_USES_DEFAULT.to_string(),
            access: "none".to_string(),
            access_custom: String::new(),
            email: String::new(),
            groups: Vec::new(),
        }
    }
}

/// `GET /admin/invites`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("cancelled") => Some((NoticeKind::Done, Text::InviteCancelledNotice)),
        _ => None,
    };
    invites_page(&who, &context, message, &[], &MakeForm::new()).await
}

fn problem_text(problems: &[Problem], field: &str) -> Option<Text> {
    problems
        .iter()
        .find(|problem| problem.field == field)
        .map(|problem| problem.text)
}

async fn invites_page(
    who: &AdminSession,
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
    form: &MakeForm,
) -> Response {
    let auth = &context.state.auth;
    let (groups, waiting, ended, mail) = tokio::join!(
        auth.groups(who),
        auth.waiting_invites(who, now()),
        auth.used_invites(who, now()),
        context.state.mail.is_set_up()
    );
    let (groups, waiting, ended) = match (groups, waiting, ended) {
        (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => {
            return server_error(error);
        }
        (Ok(groups), Ok(waiting), Ok(ended)) => (groups, waiting, ended),
    };
    // Without a mail service the "email it" box is left out.
    let mail_set_up = match mail {
        Ok(set_up) => set_up,
        Err(error) => {
            crate::mail::log_failure(&error);
            false
        }
    };
    let offers = context
        .state
        .db
        .read(crate::onboarding::offers)
        .await
        .unwrap_or_default();
    let app_boxes: Vec<crate::web::ui::Checkbox> = offers
        .iter()
        .map(|offer| crate::web::ui::Checkbox {
            value: offer.connection_id.to_string(),
            label: offer.name.clone(),
            checked: false,
        })
        .collect();
    let ui = Ui::current();
    let days_problem = problem_text(problems, "days");
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::InvitesTitle), crate::web::ui::PageHead::lead(ui.t(Text::InvitesIntro)).more(html! { (ui.t(Text::InvitesIntroMore)) (' ') (ui.t(Text::InviteMembersHint)) })))
        (super::admin_page_access::users_tabs(&ui, crate::web::pages::common::ADMIN_INVITES))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        p { a href=(crate::web::pages::common::ADMIN_WELCOME) { (ui.t(Text::WelcomeEditLink)) } }
        (crate::web::ui::section(&ui, "make", Text::InviteMakeHeading, None, html! {
        form method="post" action=(ADMIN_INVITES) novalidate {
            // One short list, not seven radios (#201).
            div.field.field-has-problem[days_problem.is_some()] {
                label.label for="days" { (ui.t(Text::InviteDaysLegend)) }
                @if let Some(problem) = days_problem {
                    (field_problem(&ui, None, problem))
                }
                select.text-input.short-input #days name="days" {
                    @for days in 1..=INVITE_DAYS_MAX {
                        option value=(days) selected[days == form.days] {
                            (ui.t(Text::InviteDaysChoice { days: i64::from(days) }))
                        }
                    }
                }
            }
            (text_field(&ui, &TextField {
                name: "uses",
                label: Text::InviteUsesLabel,
                hint: Some(Text::InviteUsesHint { max: i64::from(INVITE_USES_MAX) }),
                value: &form.uses,
                problem: problem_text(problems, "uses"),
                autocomplete: "off",
                input: InputKind::Digits,
            }))
            // How long the account lasts: separate from how long the link works.
            div.field.field-has-problem[problem_text(problems, "access").is_some()] {
                label.label for="access" { (ui.t(Text::InviteAccessLegend)) }
                p.hint #access-hint { (ui.t(Text::InviteAccessHint)) }
                @if let Some(problem) = problem_text(problems, "access") {
                    (field_problem(&ui, None, problem))
                }
                select.text-input.short-input #access name="access" aria-describedby="access-hint" {
                    option value="none" selected[form.access == "none"] { (ui.t(Text::InviteAccessNoEnd)) }
                    @for days in ACCESS_CHOICES {
                        option value=(days) selected[form.access == days.to_string()] {
                            @if days == 365 {
                                (ui.t(Text::InviteAccessYear))
                            } @else {
                                (ui.t(Text::AccessDaysShown { days: i64::from(days) }))
                            }
                        }
                    }
                    option value="custom" selected[form.access == "custom"] { (ui.t(Text::InviteAccessCustomChoice)) }
                }
            }
            (text_field(&ui, &TextField {
                name: "access_custom",
                label: Text::InviteAccessCustomLabel { max: i64::from(ACCESS_DAYS_MAX) },
                hint: None,
                value: &form.access_custom,
                problem: None,
                autocomplete: "off",
                input: InputKind::Digits,
            }))
            (checkboxes(&ui, "group", Text::InviteGroupsLegend, &group_boxes(&groups, &form.groups), Text::NoGroupsToChoose))
            // Step 37: joining also makes accounts in these apps.
            @if !app_boxes.is_empty() {
                (checkboxes(&ui, "app", Text::InviteAppsLegend, &app_boxes, Text::NoGroupsToChoose))
                p.hint { (ui.t(Text::InviteAppsHint)) }
            }
            @if mail_set_up {
                (text_field(&ui, &TextField {
                    name: "email",
                    label: Text::InviteEmailLabel,
                    hint: Some(Text::InviteEmailHint),
                    value: &form.email,
                    problem: problem_text(problems, "email"),
                    autocomplete: "off",
                    input: InputKind::Username,
                }))
            }
            (submit_button(&ui, Text::MakeInviteButton))
        }
        }))

        (crate::web::ui::section(&ui, "waiting-heading", Text::InvitesWaitingHeading, None, html! {
        @if waiting.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::InvitesNoneWaiting, Text::InvitesNoneWaitingHow, Some("#make")))
        } @else {
            (table_box("waiting-heading", html! {
                table {
                    thead {
                        tr {
                            th scope="col" { (ui.t(Text::ColumnMadeBy)) }
                            th scope="col" { (ui.t(Text::ColumnWorksUntil)) }
                            th scope="col" { (ui.t(Text::ColumnUsed)) }
                            th scope="col" { (ui.t(Text::ColumnAccess)) }
                            th scope="col" { (ui.t(Text::ColumnGroups)) }
                            th scope="col" { (ui.t(Text::ColumnActions)) }
                        }
                    }
                    tbody {
                        @for invite in &waiting {
                            @let until = Moment::in_zone(invite.expires_at, &ui.time_zone);
                            tr {
                                td {
                                    @match &invite.made_by {
                                        Some(name) => (name),
                                        None => (ui.t(Text::DeletedAccount)),
                                    }
                                }
                                td { time datetime=(until.machine) { (until.shown) } }
                                td { (ui.t(Text::InviteUsesOf { used: invite.uses, max: invite.max_uses })) }
                                td { (access_words(&ui, invite.access_days)) }
                                td {
                                    @if invite.groups.is_empty() {
                                        (ui.t(Text::NoneShort))
                                    } @else {
                                        @for name in &invite.groups {
                                            (name) br;
                                        }
                                    }
                                }
                                td {
                                    (button_with_value(&ui, ADMIN_INVITES_CANCEL, "id", &invite.id.get().to_string(), Text::CancelInviteButton, None))
                                }
                            }
                        }
                    }
                }
            }))
        }
        }))

        (crate::web::ui::section(&ui, "ended-heading", Text::InvitesUsedHeading, None, html! {
        @if ended.is_empty() {
            p { (ui.t(Text::InvitesNoneUsed)) }
        } @else {
            (table_box("ended-heading", html! {
                table {
                    thead {
                        tr {
                            th scope="col" { (ui.t(Text::ColumnMadeBy)) }
                            th scope="col" { (ui.t(Text::ColumnJoined)) }
                            th scope="col" { (ui.t(Text::ColumnUsed)) }
                            th scope="col" { (ui.t(Text::ColumnAccess)) }
                            th scope="col" { (ui.t(Text::ColumnHowItEnded)) }
                        }
                    }
                    tbody {
                        @for invite in &ended {
                            tr {
                                td {
                                    @match &invite.made_by {
                                        Some(name) => (name),
                                        None => (ui.t(Text::DeletedAccount)),
                                    }
                                }
                                td {
                                    @if invite.joins.is_empty() {
                                        (ui.t(Text::InviteNobodyJoined))
                                    } @else {
                                        @for join in &invite.joins {
                                            @let when = Moment::in_zone(join.used_at, &ui.time_zone);
                                            @match &join.username {
                                                Some(name) => (name),
                                                None => (ui.t(Text::DeletedAccount)),
                                            }
                                            br;
                                            time datetime=(when.machine) { (when.shown) }
                                            br;
                                        }
                                    }
                                }
                                td { (ui.t(Text::InviteUsesOf { used: invite.uses, max: invite.max_uses })) }
                                td { (access_words(&ui, invite.access_days)) }
                                td {
                                    @match invite.ended {
                                        InviteEnd::UsedUp => (ui.t(Text::InviteEndUsedUp)),
                                        InviteEnd::Cancelled => (ui.t(Text::InviteEndCancelled)),
                                        InviteEnd::RunOut => (ui.t(Text::InviteEndRunOut)),
                                        InviteEnd::MakerNotAdmin => (ui.t(Text::InviteEndMakerNotAdmin)),
                                    }
                                }
                            }
                        }
                    }
                }
            }))
        }
        }))
        p { a href=(ADMIN_USERS) { (ui.t(Text::BackToUsersLink)) } }
    };
    page(&ui, Text::InvitesTitle, !problems.is_empty(), main)
}

/// "30 days" or "No end".
fn access_words(ui: &Ui, days: Option<u16>) -> String {
    match days {
        Some(days) => ui
            .t(Text::AccessDaysShown {
                days: i64::from(days),
            })
            .to_string(),
        None => ui.t(Text::AccessNoEndShort).to_string(),
    }
}

/// What came of emailing an invite.
#[derive(Clone, Copy)]
enum EmailSent {
    Sent,
    Failed,
    /// The hourly limit was reached.
    Limit,
}

/// Emails the invite to `to`: the link, the code and when it ends. The
/// address is used here and not kept.
async fn email_invite(
    who: &AdminSession,
    context: &Context,
    to: &str,
    made: &NewInvite,
) -> EmailSent {
    let ui = Ui::current();
    let Some(link) = full_link(&context.state, &join_path(&made.code)).await else {
        crate::mail::log_no_address();
        return EmailSent::Failed;
    };
    let until = Moment::in_zone(made.expires_at, &ui.time_zone);
    let text = [
        ui.t(Text::InviteMailBody).to_string(),
        link,
        format!(
            "{}\n{}",
            ui.t(Text::InviteMailCodeLabel),
            invite_code_shown(&made.code)
        ),
        format!("{}\n{}", ui.t(Text::InviteMailUntilLabel), until.shown),
        ui.t(Text::InviteMailFooter).to_string(),
    ]
    .join("\n\n");
    let subject = ui
        .t(Text::InviteMailSubject)
        .replace("{site}", &ui.site_name);
    let message = match Message::new(to, &subject, &text) {
        Ok(message) => message,
        Err(error) => {
            crate::mail::log_invite_not_made(&error);
            return EmailSent::Failed;
        }
    };
    // Only a message that can really be sent uses up one of the hour's.
    match context.state.auth.count_invite_email(now()).await {
        Ok(true) => {}
        Ok(false) => return EmailSent::Limit,
        Err(error) => {
            crate::mail::log_invite_not_counted(&error);
            return EmailSent::Failed;
        }
    }
    match context.state.mail.send(message, now()).await {
        Ok(()) => {}
        Err(error) => {
            crate::mail::log_failure(&error);
            return EmailSent::Failed;
        }
    }
    // The email went; a log that can't be written is said on the server.
    if let Err(error) = context
        .state
        .auth
        .note_invite_emailed(who, context.from, now())
        .await
    {
        crate::mail::log_not_logged(&error);
    }
    EmailSent::Sent
}

/// The path of the join page with the code filled in.
fn join_path(code: &str) -> String {
    format!("{}?code={}", JOIN, code)
}

/// `POST /admin/invites`: makes the invite and shows it on this page, once.
pub async fn make(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let form = MakeForm {
        days: answer(&answers, "days").parse::<u8>().unwrap_or(0),
        uses: answer(&answers, "uses").trim().to_string(),
        access: answer(&answers, "access").to_string(),
        access_custom: answer(&answers, "access_custom").trim().to_string(),
        email: answer(&answers, "email").trim().to_string(),
        groups: ticked_groups(&answers),
    };
    let uses = form.uses.parse::<u8>().unwrap_or(0);
    // The page is drawn again with these in the boxes when something is
    // wrong, so the person doesn't type everything twice.
    let again = |problem: Problem| {
        let days = if (1..=INVITE_DAYS_MAX).contains(&form.days) {
            form.days
        } else {
            INVITE_DAYS_DEFAULT
        };
        let redrawn = MakeForm {
            days,
            uses: form.uses.clone(),
            access: if form.access == "custom" || access_from(&form.access, "").is_ok() {
                form.access.clone()
            } else {
                "none".to_string()
            },
            access_custom: form.access_custom.clone(),
            email: form.email.clone(),
            groups: form.groups.clone(),
        };
        (redrawn, problem)
    };
    // An address is used only when a mail service is set up; otherwise the
    // form doesn't offer the box, and anything sent in it is ignored.
    let mail_ready = if form.email.is_empty() {
        Ok(false)
    } else {
        context.state.mail.is_set_up().await
    };
    if matches!(mail_ready, Ok(true)) && crate::mail::parse_address(&form.email).is_none() {
        let (form, problem) = again(Problem {
            field: "email",
            text: Text::NotAnEmailAddress,
        });
        return invites_page(&who, &context, None, &[problem], &form).await;
    }
    // A bad number is said before anything is made; the form comes back as
    // it was sent.
    let Ok(access_days) = access_from(&form.access, &form.access_custom) else {
        let (form, problem) = again(Problem {
            field: "access",
            text: Text::InviteAccessProblem {
                max: i64::from(ACCESS_DAYS_MAX),
            },
        });
        return invites_page(&who, &context, None, &[problem], &form).await;
    };
    let outcome = context
        .state
        .auth
        .make_invite(
            &who,
            form.groups.clone(),
            form.days,
            uses,
            access_days,
            context.from,
            now(),
        )
        .await;
    let made = match outcome {
        Err(error) => return server_error(error),
        Ok(NewInviteOutcome::DaysRefused) => {
            let (form, problem) = again(Problem {
                field: "days",
                text: Text::InviteDaysProblem {
                    max: i64::from(INVITE_DAYS_MAX),
                },
            });
            return invites_page(&who, &context, None, &[problem], &form).await;
        }
        Ok(NewInviteOutcome::UsesRefused) => {
            let (form, problem) = again(Problem {
                field: "uses",
                text: Text::InviteUsesProblem {
                    max: i64::from(INVITE_USES_MAX),
                },
            });
            return invites_page(&who, &context, None, &[problem], &form).await;
        }
        Ok(NewInviteOutcome::AccessRefused) => {
            let (form, problem) = again(Problem {
                field: "access",
                text: Text::InviteAccessProblem {
                    max: i64::from(ACCESS_DAYS_MAX),
                },
            });
            return invites_page(&who, &context, None, &[problem], &form).await;
        }
        Ok(NewInviteOutcome::Made(made)) => made,
    };
    let apps: Vec<i64> = answers
        .all("app")
        .filter_map(|app| app.parse().ok())
        .collect();
    if !apps.is_empty() {
        let invite = made.id.get();
        if let Err(error) = context
            .state
            .db
            .call(move |db| crate::onboarding::set_invite_apps(db, invite, &apps))
            .await
        {
            return server_error(crate::auth::AuthError::Db(error));
        }
    }
    // The link is built from Bottleship's own configured address when it is known
    // (the same one the email uses); otherwise from the address this page
    // was opened at.
    let link = match full_link(&context.state, &join_path(&made.code)).await {
        Some(link) => link,
        None => {
            let host = context
                .host
                .as_deref()
                .map(|host| host.rsplit_once(':').map_or(host, |(name, _)| name))
                .unwrap_or_default();
            format!(
                "{}{}",
                site_url(&context, host).await.trim_end_matches('/'),
                join_path(&made.code)
            )
        }
    };
    let emailed = match mail_ready {
        Ok(true) => Some(email_invite(&who, &context, &form.email, &made).await),
        Ok(false) => None,
        Err(error) => {
            crate::mail::log_failure(&error);
            Some(EmailSent::Failed)
        }
    };
    let ui = Ui::current();
    let until = Moment::in_zone(made.expires_at, &ui.time_zone);
    let main = html! {
        h1 { (ui.t(Text::InviteMadeTitle)) }
        @match emailed {
            Some(EmailSent::Sent) => (notice(&ui, NoticeKind::Done, Text::InviteEmailSentNotice)),
            Some(EmailSent::Failed) => (notice(&ui, NoticeKind::Important, Text::InviteEmailFailedNotice)),
            Some(EmailSent::Limit) => (notice(&ui, NoticeKind::Important, Text::InviteEmailLimitNotice)),
            None => {}
        }
        p { (ui.t(Text::InviteMadeBody)) }
        @if let Some(qr) = qr_code(&ui, &link, Text::InviteQrLabel) {
            p { (qr) }
            p.hint { (ui.t(Text::InviteQrHint)) }
        }
        dl {
            dt { (ui.t(Text::InviteLinkLabel)) }
            dd { code id="invite-link" { (link) } }
            dt { (ui.t(Text::InviteCodeLabel)) }
            dd { code id="invite-code" { (invite_code_shown(&made.code)) } }
            dt { (ui.t(Text::InviteUsesLabel)) }
            dd { (ui.t(Text::InviteMadeUses { max: made.max_uses })) }
            dt { (ui.t(Text::InviteWorksUntil)) }
            dd { time datetime=(until.machine) { (until.shown) } }
        }
        (notice(&ui, NoticeKind::Important, Text::InviteShownOnce))
        p { a href=(ADMIN_INVITES) { (ui.t(Text::BackToInvitesLink)) } }
    };
    page(&ui, Text::InviteMadeTitle, false, main)
}

/// `POST /admin/invites/cancel`.
pub async fn cancel(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_INVITES);
    };
    match context
        .state
        .auth
        .cancel_invite(&who, InviteId::new(id), context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect("/admin/invites?notice=cancelled"),
    }
}
