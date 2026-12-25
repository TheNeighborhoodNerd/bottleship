//! Invites in the admin backend (f47, roadmap steps 15 and 20): make one (a
//! link, a QR code, a short code, optionally emailed), see the ones waiting
//! to be used and who joined with the ones that ended, and cancel one. The
//! person who opens the link uses the join page ([`super::join`]).

use crate::web::confirm::Confirmed;
use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{
    ACCESS_DAYS_MAX, AdminSession, GroupId, INVITE_DAYS_DEFAULT, INVITE_DAYS_MAX, InviteEdit,
    InviteEdited, InviteId, NEVER_EXPIRES, NewInvite, NewInviteOutcome, invite_code_shown,
};
use crate::mail::Message;
use crate::web::clock::Moment;
use crate::web::pages::admin_users::{group_boxes, ticked_groups};
use crate::web::pages::common::{
    ADMIN_INVITES, ADMIN_USERS, JOIN, answer, redirect, server_error, site_url,
};
use crate::web::pages::email_links::full_link;
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, checkboxes, field_problem, hidden_field, notice,
    page, problem_list, qr_code, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// What the make form holds: the defaults, or what was sent last time.
struct MakeForm {
    /// A number of days, 1 to a week.
    link: String,
    /// Changing this waiting invite (its number) instead of making a new one.
    editing: Option<i64>,
    /// The set of steps (`join_sets` id), or empty for the standard ones.
    set: String,
    /// The apps ticked.
    ticked_apps: Vec<i64>,
    /// Drawn first, with nothing chosen yet: the apps' own defaults show.
    fresh: bool,
    /// What was sent for each app's own choices (`opt_…`, `lib_…`), kept when
    /// the page is drawn again.
    picked: Vec<(String, String)>,
    /// What "Access lasts" was set to: `none`, a number of days from the
    /// list, or `custom`.
    access: String,
    /// The number typed when `access` is `custom`.
    access_custom: String,
    email: String,
    groups: Vec<GroupId>,
}

/// Reads the "link works for" choice: 1 to a week.
fn days_from(choice: &str) -> Option<u8> {
    choice
        .parse::<u8>()
        .ok()
        .filter(|days| (1..=INVITE_DAYS_MAX).contains(days))
}

/// "No end", or the time.
pub(super) fn works_until(ui: &Ui, expires_at: i64) -> Markup {
    if expires_at == NEVER_EXPIRES {
        return html! { (ui.t(Text::InviteAccessNoEnd)) };
    }
    let until = Moment::in_zone(expires_at, &ui.time_zone);
    html! { time datetime=(until.machine) { (until.shown) } }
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
            link: INVITE_DAYS_DEFAULT.to_string(),
            editing: None,
            set: String::new(),
            ticked_apps: Vec::new(),
            fresh: true,
            picked: Vec::new(),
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
        Some("edited") => Some((NoticeKind::Done, Text::InviteEditedNotice)),
        Some("edited_elsewhere") => {
            Some((NoticeKind::Important, Text::InviteSignInElsewhereNotice))
        }
        Some("gone") => Some((NoticeKind::Important, Text::InviteGoneNotice)),
        _ => None,
    };
    let mut form = MakeForm::new();
    // A new invite starts from the choices saved as each app's defaults.
    let saved = context
        .state
        .db
        .read(|db| {
            Ok((
                crate::onboarding::invite_defaults(db)?,
                crate::onboarding::app_choices(db)?,
            ))
        })
        .await
        .unwrap_or_default();
    if !saved.0.is_empty() {
        form.picked = picked_from(&saved.1, &saved.0);
        form.fresh = false;
    }
    if let Some(id) = context
        .query
        .get("like")
        .and_then(|id| id.parse::<i64>().ok())
    {
        form = form_like(&who, &context, InviteId::new(id))
            .await
            .unwrap_or(form);
    }
    // Changing a waiting invite: the same form, filled with what it has.
    if let Some(id) = context
        .query
        .get("edit")
        .and_then(|id| id.parse::<i64>().ok())
        && let Some(mut filled) = form_like(&who, &context, InviteId::new(id)).await
    {
        filled.editing = Some(id);
        form = filled;
    }
    invites_page(&who, &context, message, &[], &form).await
}

/// The form's answers for stored app choices (an invite's, or the defaults
/// saved for an app). Every choice is written out, so what was not stored
/// shows as the app's own default rather than as nothing.
fn picked_from(
    known: &[crate::onboarding::AppChoices],
    stored: &[(i64, String, String)],
) -> Vec<(String, String)> {
    use crate::integrations::ChoiceKind;
    let mut picked = Vec::new();
    for app in known {
        for choice in &app.choices {
            let name = option_name(app.connection_id, &choice.key);
            let value = stored
                .iter()
                .find(|(connection, key, _)| *connection == app.connection_id && *key == choice.key)
                .map_or_else(|| choice.default.to_string(), |(_, _, value)| value.clone());
            match choice.kind {
                ChoiceKind::Toggle if value == "1" => picked.push((name, value)),
                ChoiceKind::Toggle => {}
                ChoiceKind::Number => picked.push((name, value)),
            }
        }
        for (connection, key, value) in stored {
            if *connection == app.connection_id && key == "libraries" {
                for id in value.split(',') {
                    picked.push((format!("lib_{connection}"), id.to_string()));
                }
            }
        }
    }
    picked
}

/// The make form filled the way invite `id` was made ("Make another like
/// this"): link time, access time, groups, apps and each app's choices. The
/// code is never part of it.
async fn form_like(who: &AdminSession, context: &Context, id: InviteId) -> Option<MakeForm> {
    let like = context.state.auth.invite_like(who, id).await.ok()??;
    let invite = id.get();
    let ((ticked_apps, stored), known) = context
        .state
        .db
        .read(move |db| {
            Ok((
                crate::onboarding::invite_template(db, invite)?,
                crate::onboarding::app_choices(db)?,
            ))
        })
        .await
        .ok()?;
    let picked = picked_from(&known, &stored);
    let (access, access_custom) = match like.access_days {
        None => ("none".to_string(), String::new()),
        Some(days) if ACCESS_CHOICES.contains(&days) => (days.to_string(), String::new()),
        Some(days) => ("custom".to_string(), days.to_string()),
    };
    Some(MakeForm {
        link: like.days.to_string(),
        editing: None,
        set: like.set_id.map(|id| id.to_string()).unwrap_or_default(),
        ticked_apps,
        fresh: false,
        picked,
        access,
        access_custom,
        email: String::new(),
        groups: like.groups,
    })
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
            checked: form.ticked_apps.contains(&offer.connection_id),
        })
        .collect();
    let app_forms = app_forms(context).await;
    let join_sets = context
        .state
        .db
        .read(crate::welcome::sets)
        .await
        .unwrap_or_default();
    let invite_apps = context
        .state
        .db
        .read(crate::onboarding::apps_by_invite)
        .await
        .unwrap_or_default();
    let invite_sets = context
        .state
        .db
        .read(crate::welcome::set_names_by_invite)
        .await
        .unwrap_or_default();
    let list_heading = if context.query.get("part") == Some("ended") {
        Text::InvitesUsedHeading
    } else {
        Text::InvitesWaitingHeading
    };
    let ui = Ui::current();
    let days_problem = problem_text(problems, "days");
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::InvitesTitle), crate::web::ui::PageHead::lead(ui.t(Text::InvitesIntro)).more(html! { (ui.t(Text::InvitesIntroMore)) (' ') (ui.t(Text::InviteMembersHint)) })))
        (invites_tabs(&ui, crate::web::pages::common::ADMIN_INVITES))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        (crate::web::ui::section(&ui, "make", if form.editing.is_some() { Text::InviteEditHeading } else { Text::InviteMakeHeading }, None, html! {
        form method="post" action=(ADMIN_INVITES) novalidate {
            @if let Some(id) = form.editing {
                (hidden_field("edit", &id.to_string()))
                p.hint { (ui.t(Text::InviteEditHint)) }
            }
            // One short list, not seven radios (#201). A link is for one
            // person; the longer it stays open the easier it is to misuse, so
            // anything over a day says so (hidden again by the style sheet
            // while 1 day is chosen).
            div.field.field-has-problem[days_problem.is_some()].invite-days {
                label.label for="days" { (ui.t(Text::InviteDaysLegend)) }
                p.hint #days-hint { (ui.t(Text::InviteDaysHint)) }
                @if let Some(problem) = days_problem {
                    (field_problem(&ui, None, problem))
                }
                select.text-input.short-input #days name="days" aria-describedby=(crate::web::ui::INVITE_DAYS_DESCRIBED) {
                    @for days in 1..=INVITE_DAYS_MAX {
                        option value=(days) selected[days.to_string() == form.link] {
                            (ui.t(Text::InviteDaysChoice { days: i64::from(days) }))
                        }
                    }
                }
                p.hint.invite-days-warning #days-warning { (ui.t(Text::InviteDaysLonger)) }
            }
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
                @for app in &app_forms {
                    (app_options_markup(&ui, app, &form.picked, form.fresh, form.editing.is_none()))
                }
            }
            @if !join_sets.is_empty() {
                div.field {
                    label.label for="join_set" { (ui.t(Text::InviteJoinPageLabel)) }
                    p.hint #join-set-hint { (ui.t(Text::InviteJoinPageHint)) }
                    select.text-input #join_set name="join_set" aria-describedby="join-set-hint" {
                        option value="" selected[form.set.is_empty()] { (ui.t(Text::InviteJoinPageStandard)) }
                        @for set in &join_sets {
                            option value=(set.id) selected[form.set == set.id.to_string()] { (set.name) }
                        }
                    }
                }
            }
            @if mail_set_up && form.editing.is_none() {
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
            (submit_button(&ui, if form.editing.is_some() { Text::InviteSaveButton } else { Text::MakeInviteButton }))
            @if form.editing.is_some() {
                (' ') a href=(ADMIN_INVITES) { (ui.t(Text::InviteEditCancel)) }
            }
        }
        }))

        (crate::web::ui::section(&ui, "invites-heading", list_heading, None, html! {
            (crate::web::pages::admin_invite_lists::lists(&ui, |key| context.query.get(key).map(str::to_string), &crate::web::pages::admin_invite_lists::Data {
                waiting: &waiting,
                ended: &ended,
                apps: &invite_apps,
                sets: &invite_sets,
                has_sets: !join_sets.is_empty(),
            }))
        }))
        p { a href=(ADMIN_USERS) { (ui.t(Text::BackToUsersLink)) } }
    };
    page(&ui, Text::InvitesTitle, !problems.is_empty(), main)
}

/// "30 days" or "No end".
pub(super) fn access_words(ui: &Ui, days: Option<u16>) -> String {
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
    let until = if made.expires_at == NEVER_EXPIRES {
        ui.t(Text::InviteAccessNoEnd).to_string()
    } else {
        Moment::in_zone(made.expires_at, &ui.time_zone).shown
    };
    let text = [
        ui.t(Text::InviteMailBody).to_string(),
        link,
        format!(
            "{}\n{}",
            ui.t(Text::InviteMailCodeLabel),
            invite_code_shown(&made.code)
        ),
        format!("{}\n{}", ui.t(Text::InviteMailUntilLabel), until),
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
        link: answer(&answers, "days").trim().to_string(),
        editing: answer(&answers, "edit").parse::<i64>().ok(),
        set: answer(&answers, "join_set").trim().to_string(),
        ticked_apps: answers
            .all("app")
            .filter_map(|app| app.parse().ok())
            .collect(),
        fresh: false,
        picked: answers
            .pairs()
            .filter(|(name, _)| name.starts_with("opt_") || name.starts_with("lib_"))
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        access: answer(&answers, "access").to_string(),
        access_custom: answer(&answers, "access_custom").trim().to_string(),
        email: answer(&answers, "email").trim().to_string(),
        groups: ticked_groups(&answers),
    };
    // The page is drawn again with these in the boxes when something is
    // wrong, so the person doesn't type everything twice.
    let again = |problem: Problem| {
        let link = if days_from(&form.link).is_some() {
            form.link.clone()
        } else {
            INVITE_DAYS_DEFAULT.to_string()
        };
        let redrawn = MakeForm {
            link,
            editing: form.editing,
            set: form.set.clone(),
            ticked_apps: form.ticked_apps.clone(),
            fresh: false,
            picked: form.picked.clone(),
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
    let Some(days) = days_from(&form.link) else {
        let (form, problem) = again(Problem {
            field: "days",
            text: Text::InviteDaysProblem {
                max: i64::from(INVITE_DAYS_MAX),
            },
        });
        return invites_page(&who, &context, None, &[problem], &form).await;
    };
    if let Some(edit_id) = form.editing {
        let edit = InviteEdit {
            groups: form.groups.clone(),
            days,
            access_days,
        };
        let done = context
            .state
            .auth
            .edit_invite(&who, InviteId::new(edit_id), edit, context.from, now())
            .await;
        let problem = match done {
            Err(error) => return server_error(error),
            Ok(InviteEdited::Done) => None,
            Ok(InviteEdited::Gone) => return redirect("/admin/invites?notice=gone"),
            Ok(InviteEdited::DaysRefused) => Some(Problem {
                field: "days",
                text: Text::InviteDaysProblem {
                    max: i64::from(INVITE_DAYS_MAX),
                },
            }),
            Ok(InviteEdited::AccessRefused) => Some(Problem {
                field: "access",
                text: Text::InviteAccessProblem {
                    max: i64::from(ACCESS_DAYS_MAX),
                },
            }),
        };
        if let Some(problem) = problem {
            let (form, problem) = again(problem);
            return invites_page(&who, &context, None, &[problem], &form).await;
        }
        let apps: Vec<i64> = answers
            .all("app")
            .filter_map(|app| app.parse().ok())
            .collect();
        let known = context
            .state
            .db
            .read(crate::onboarding::app_choices)
            .await
            .unwrap_or_default();
        let options = chosen_options(&known, &apps, &answers);
        let chosen_set = form.set.parse::<i64>().ok();
        let elsewhere = crate::onboarding::any_signs_in_elsewhere(
            &context.state.db,
            &context.state.auth.widget_sealer(),
            apps.clone(),
        )
        .await;
        let saved = context
            .state
            .db
            .call(move |db| {
                crate::onboarding::replace_invite_apps(db, edit_id, &apps, &options)?;
                crate::welcome::set_invite_set(db, edit_id, chosen_set)
            })
            .await;
        return match saved {
            Err(error) => server_error(crate::auth::AuthError::Db(error)),
            Ok(()) if elsewhere => redirect("/admin/invites?notice=edited_elsewhere"),
            Ok(()) => redirect("/admin/invites?notice=edited"),
        };
    }
    let outcome = context
        .state
        .auth
        .make_invite(
            &who,
            form.groups.clone(),
            days,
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
    let chosen_set = form.set.parse::<i64>().ok();
    if chosen_set.is_some() {
        let invite = made.id.get();
        if let Err(error) = context
            .state
            .db
            .call(move |db| crate::welcome::set_invite_set(db, invite, chosen_set))
            .await
        {
            return server_error(crate::auth::AuthError::Db(error));
        }
    }
    let apps: Vec<i64> = answers
        .all("app")
        .filter_map(|app| app.parse().ok())
        .collect();
    let elsewhere = crate::onboarding::any_signs_in_elsewhere(
        &context.state.db,
        &context.state.auth.widget_sealer(),
        apps.clone(),
    )
    .await;
    if !apps.is_empty() {
        let invite = made.id.get();
        let known = context
            .state
            .db
            .read(crate::onboarding::app_choices)
            .await
            .unwrap_or_default();
        let options = chosen_options(&known, &apps, &answers);
        // "Use these for new invites": kept as that app's defaults (what
        // differs from the app's own; nothing ticked puts its own back).
        let keep: Vec<i64> = apps
            .iter()
            .copied()
            .filter(|app| answer(&answers, &format!("defaults_{app}")) == "1")
            .collect();
        if let Err(error) = context
            .state
            .db
            .call(move |db| {
                crate::onboarding::set_invite_apps(db, invite, &apps)?;
                for (connection, chosen) in &options {
                    crate::onboarding::set_invite_options(db, invite, *connection, chosen)?;
                }
                for connection in keep {
                    let chosen = options
                        .iter()
                        .find(|(app, _)| *app == connection)
                        .map(|(_, chosen)| chosen.as_slice())
                        .unwrap_or_default();
                    crate::onboarding::set_invite_defaults(db, connection, chosen)?;
                }
                Ok(())
            })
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
    let main = html! {
        h1 { (ui.t(Text::InviteMadeTitle)) }
        @match emailed {
            Some(EmailSent::Sent) => (notice(&ui, NoticeKind::Done, Text::InviteEmailSentNotice)),
            Some(EmailSent::Failed) => (notice(&ui, NoticeKind::Important, Text::InviteEmailFailedNotice)),
            Some(EmailSent::Limit) => (notice(&ui, NoticeKind::Important, Text::InviteEmailLimitNotice)),
            None => {}
        }
        @if elsewhere {
            (notice(&ui, NoticeKind::Important, Text::InviteSignInElsewhereNotice))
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
            dt { (ui.t(Text::InviteWorksUntil)) }
            dd { (works_until(&ui, made.expires_at)) }
        }
        (notice(&ui, NoticeKind::Important, Text::InviteShownOnce))
        p {
            a href=(like_link(made.id)) { (ui.t(Text::InviteLikeLink)) }
            (' ')
            a href=(ADMIN_INVITES) { (ui.t(Text::BackToInvitesLink)) }
        }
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

/// The address that opens the make form filled like invite `id`.
pub(super) fn like_link(id: InviteId) -> String {
    [ADMIN_INVITES, "?like=", &id.get().to_string(), "#make"].concat()
}

/// One app's own choices for an invite, and its libraries if they could be read.
struct AppForm {
    choices: crate::onboarding::AppChoices,
    /// `None`: the app could not be asked, or has none to list.
    libraries: Option<Vec<(String, String)>>,
}

/// The apps that let an invite choose something, with their libraries read
/// from the app now (a short wait for an app that is down is the price).
async fn app_forms(context: &Context) -> Vec<AppForm> {
    let sealer = context.state.auth.widget_sealer();
    let all = context
        .state
        .db
        .read(crate::onboarding::app_choices)
        .await
        .unwrap_or_default();
    let mut forms = Vec::new();
    for choices in all {
        let mut libraries = None;
        if choices.libraries {
            let connection = choices.connection_id;
            let sealer = sealer.clone();
            let reach = context
                .state
                .db
                .read(move |db| crate::onboarding::reach(db, &sealer, connection))
                .await
                .ok()
                .flatten();
            if let Some(reach) = reach {
                libraries = crate::integrations::read_libraries(
                    &reach.integration,
                    &reach.target,
                    &reach.key,
                )
                .await
                .ok();
            }
        }
        forms.push(AppForm { choices, libraries });
    }
    forms
}

/// The name a choice's box has in the form.
fn option_name(connection: i64, key: &str) -> String {
    format!("opt_{connection}_{key}")
}

/// What one app gives, as boxes under the app list: yes/no choices, numbers
/// and libraries. They are used only for the apps ticked above.
fn app_options_markup(
    ui: &Ui,
    app: &AppForm,
    picked: &[(String, String)],
    first: bool,
    can_save_defaults: bool,
) -> Markup {
    use crate::integrations::ChoiceKind;
    let connection = app.choices.connection_id;
    let sent = |name: &str| {
        picked
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    };
    // A form drawn first has nothing sent yet: the app's own default shows.
    html! {
        fieldset.field.app-options {
            legend.label { (app.choices.name) (':') (' ') (ui.t(Text::InviteAppGives)) }
            @for choice in &app.choices.choices {
                @let name = option_name(connection, &choice.key);
                @match choice.kind {
                    ChoiceKind::Toggle => {
                        div.choice {
                            input type="checkbox" id=(name) name=(name) value="1"
                                checked[if first { choice.default == 1 } else { sent(&name) == Some("1") }];
                            label for=(name) { (choice.label) }
                        }
                    }
                    ChoiceKind::Number => {
                        div.field {
                            label.label for=(name) { (choice.label) }
                            input.text-input.short-input type="text" id=(name) name=(name)
                                inputmode="numeric" autocomplete="off"
                                value=(sent(&name).map_or_else(|| choice.default.to_string(), str::to_string));
                        }
                    }
                }
            }
            @if app.choices.libraries {
                @match &app.libraries {
                    Some(libraries) if !libraries.is_empty() => {
                        @let lib = format!("lib_{connection}");
                        p.hint { (ui.t(Text::InviteLibrariesHint)) }
                        div.choices {
                            @for (index, (label, id)) in libraries.iter().enumerate() {
                                @let box_id = format!("{lib}-{index}");
                                div.choice {
                                    input type="checkbox" id=(box_id) name=(lib) value=(id)
                                        checked[picked.iter().any(|(field, value)| *field == lib && value == id)];
                                    label for=(box_id) { (label) }
                                }
                            }
                        }
                    }
                    _ => { p.hint { (app.choices.name) (':') (' ') (ui.t(Text::InviteLibrariesUnread)) } }
                }
            }
            @if can_save_defaults {
                @let keep = format!("defaults_{connection}");
                div.choice {
                    input type="checkbox" id=(keep) name=(keep) value="1";
                    label for=(keep) { (ui.t_with(Text::InviteAppsSaveDefaults, &app.choices.name)) }
                }
            }
        }
    }
}

/// What the form chose for the apps that were ticked, ready to keep with the
/// invite: only values that differ from the app's own default are kept, and
/// no library ticked means every library.
fn chosen_options(
    forms: &[crate::onboarding::AppChoices],
    ticked: &[i64],
    answers: &crate::web::form::FormAnswers,
) -> Vec<(i64, Vec<(String, String)>)> {
    use crate::integrations::{CHOICE_NUMBER_MAX, ChoiceKind};
    let mut found = Vec::new();
    for app in forms
        .iter()
        .filter(|app| ticked.contains(&app.connection_id))
    {
        let mut chosen = Vec::new();
        for choice in &app.choices {
            let name = option_name(app.connection_id, &choice.key);
            match choice.kind {
                ChoiceKind::Toggle => {
                    let on = i64::from(answer(answers, &name) == "1");
                    if on != choice.default {
                        chosen.push((choice.key.clone(), on.to_string()));
                    }
                }
                ChoiceKind::Number => {
                    if let Ok(number) = answer(answers, &name).trim().parse::<i64>()
                        && (0..=CHOICE_NUMBER_MAX).contains(&number)
                        && number != choice.default
                    {
                        chosen.push((choice.key.clone(), number.to_string()));
                    }
                }
            }
        }
        let lib = format!("lib_{}", app.connection_id);
        let libraries: Vec<&str> = answers.all(&lib).collect();
        if app.libraries && !libraries.is_empty() {
            chosen.push(("libraries".to_string(), libraries.join(",")));
        }
        if !chosen.is_empty() {
            found.push((app.connection_id, chosen));
        }
    }
    found
}

/// The tabs of Invites. Apps points at today's Apps page.
pub fn invites_tabs(ui: &Ui, current: &str) -> Markup {
    use crate::web::pages::common::{ADMIN_CONNECTIONS, ADMIN_INVITES, ADMIN_JOIN_PAGES};
    use crate::web::pieces::tabs;
    let label = ui.t(Text::InvitesTabsLabel);
    let parts = [
        (ADMIN_INVITES, ui.t(Text::InvitesTabInvites)),
        (ADMIN_JOIN_PAGES, ui.t(Text::InvitesTabJoinPages)),
        (ADMIN_CONNECTIONS, ui.t(Text::InvitesTabApps)),
    ];
    tabs::strip(&tabs::Strip {
        label: &label,
        tabs: parts
            .iter()
            .map(|(href, name)| tabs::Tab {
                href: (*href).to_string(),
                label: name,
                count: None,
                current: *href == current,
            })
            .collect(),
        out: Vec::new(),
        out_label: "",
        live: None,
    })
}
