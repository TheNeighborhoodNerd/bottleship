//! Admin → Announcements (roadmap step 22, f15): short messages at the top
//! of Bottleship's pages for a while, for everyone, signed-in people, or groups.

use axum::response::Response;
use maud::{Markup, html};

use crate::announcements::{
    Announcement, Audience, Kind, MAX_AT_ONCE, MAX_DAYS_AHEAD, MAX_MESSAGE_CHARS, NewAnnouncement,
    Refused, Stage,
};
use crate::auth::{AdminSession, AuthError, Event, GroupInfo, TwoStepAdminSession};
use crate::mastodon::Trouble;
use crate::web::clock::{Moment, parse_local};
use crate::web::form::FormAnswers;
use crate::web::pages::admin_users::{group_boxes, ticked_groups};
use crate::web::pages::common::{
    ADMIN_ANNOUNCEMENTS, ADMIN_ANNOUNCEMENTS_DELETE, ADMIN_ANNOUNCEMENTS_END,
    ADMIN_ANNOUNCEMENTS_MASTODON, answer, button_with_value, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    CheckboxField, Choice, InputKind, NoticeKind, Problem, TextField, Ui, checkbox_field,
    checkboxes, choices, comma_list, field_problem, hidden_field, labelled_value, notice, page,
    problem_list, spaced, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// What the form holds, as typed.
#[derive(Debug, Clone, Default)]
struct Form {
    message: String,
    kind: String,
    who: String,
    start: String,
    end: String,
    groups_ticked: Vec<crate::auth::GroupId>,
    /// "Also post to Mastodon": never kept for the next time.
    mastodon: bool,
}

impl Form {
    fn from_answers(answers: &FormAnswers) -> Self {
        Self {
            message: answer(answers, "message").to_string(),
            kind: answer(answers, "kind").to_string(),
            who: answer(answers, "who").to_string(),
            start: answer(answers, "start").to_string(),
            end: answer(answers, "end").to_string(),
            groups_ticked: ticked_groups(answers),
            mastodon: answer(answers, "mastodon") == "1",
        }
    }
}

/// `GET /admin/announcements`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let notice = context.query.get("notice");
    // What went wrong with Mastodon is one of a few fixed words, never text
    // taken from the address.
    let trouble = notice
        .and_then(|notice| notice.strip_prefix("post_"))
        .and_then(Trouble::from_code);
    let message = match notice {
        Some("made") => Some(Text::AnnouncementMadeNotice),
        Some("posted") => Some(Text::AnnouncementMadeAndPostedNotice),
        Some("mastodon_saved") => Some(Text::MastodonSavedNotice),
        Some("mastodon_removed") => Some(Text::MastodonRemovedNotice),
        Some("owner_only") => Some(Text::OwnerOnlyNotice),
        Some(_) if trouble.is_some() => trouble.map(trouble_text),
        Some("ended") => Some(Text::AnnouncementEndedNotice),
        Some("deleted") => Some(Text::AnnouncementDeletedNotice),
        _ => None,
    };
    render(&who, &context, &Form::default(), message, &[]).await
}

async fn render(
    who: &AdminSession,
    context: &Context,
    form: &Form,
    saved: Option<Text>,
    problems: &[Problem],
) -> Response {
    let (all, groups) = match (
        context.announcements().all().await,
        context.state.auth.groups(who).await,
    ) {
        (Err(error), _) | (_, Err(error)) => return server_error(error),
        (Ok(all), Ok(groups)) => (all, groups),
    };
    let mastodon_at = context
        .state
        .db
        .read(crate::mastodon::shown)
        .await
        .ok()
        .flatten();
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::AnnouncementsTitle), crate::web::ui::PageHead::lead(ui.t(Text::AnnouncementsIntro)).more(ui.t(Text::AnnouncementsIntroMore))))
        @if let Some(saved) = saved {
            (notice(&ui, NoticeKind::Done, saved))
        }
        (crate::web::ui::section(&ui, "announcements-heading", Text::AnnouncementsListHeading, None, html! {
            @if all.is_empty() {
                (crate::web::ui::empty_state(&ui, Text::AnnouncementsNoneNow, Text::AnnouncementsNoneHow, Some("#announcement-new")))
            } @else {
                ul {
                    @for announcement in &all {
                        (announcement_row(&ui, announcement, &groups))
                    }
                }
            }
        }))
        (crate::web::ui::section(&ui, "announcement-new", Text::AnnouncementNewHeading, None, html! {
            (new_form(&ui, form, &groups, problems, mastodon_at.is_some()))
        }))
        (crate::web::ui::section(&ui, "mastodon", Text::MastodonHeading, None, mastodon_section(&ui, mastodon_at.as_deref(), problems)))
    };
    page(&ui, Text::AnnouncementsTitle, !problems.is_empty(), main)
}

fn announcement_row(ui: &Ui, announcement: &Announcement, groups: &[GroupInfo]) -> Markup {
    let at = now();
    let stage = announcement.stage(at);
    let zone = &ui.time_zone;
    let who = match &announcement.audience {
        Audience::Everyone => ui.t(Text::AnnouncementWhoEveryone).into_owned(),
        Audience::SignedIn => ui.t(Text::AnnouncementWhoSignedIn).into_owned(),
        Audience::Groups(ids) => {
            let names: Vec<&str> = groups
                .iter()
                .filter(|group| ids.contains(&group.id))
                .map(|group| group.name.as_str())
                .collect();
            format!(
                "{}{}{}",
                ui.t(Text::AnnouncementWhoGroups),
                ui.t(Text::ChoiceSeparator),
                comma_list(&names)
            )
        }
    };
    let kind = match announcement.kind {
        Kind::Information => Text::BannerInformation,
        Kind::Warning => Text::BannerWarning,
    };
    let stage_text = match stage {
        Stage::Waiting => Text::AnnouncementWaiting,
        Stage::Showing => Text::AnnouncementShowing,
        Stage::Over => Text::AnnouncementOver,
    };
    let id = announcement.id.to_string();
    html! {
        li {
            p {
                strong { (ui.t(kind)) }
                (spaced("", &announcement.message))
            }
            (labelled_value(ui, Text::AnnouncementStageLabel, &ui.t(stage_text)))
            (labelled_value(ui, Text::AnnouncementWhoLabel, &who))
            (labelled_value(ui, Text::AnnouncementStartsLabel, &Moment::in_zone(announcement.starts_at, zone).shown))
            (labelled_value(ui, Text::AnnouncementEndsLabel, &Moment::in_zone(announcement.ends_at, zone).shown))
            @if stage != Stage::Over {
                (button_with_value(ui, ADMIN_ANNOUNCEMENTS_END, "id", &id, Text::AnnouncementEndButton, Some((Text::AnnouncementContext, &announcement.message))))
            }
            (button_with_value(ui, ADMIN_ANNOUNCEMENTS_DELETE, "id", &id, Text::AnnouncementDeleteButton, Some((Text::AnnouncementContext, &announcement.message))))
        }
    }
}

fn trouble_text(trouble: Trouble) -> Text {
    match trouble {
        Trouble::Key => Text::AnnouncementPostKey,
        Trouble::SlowDown => Text::AnnouncementPostSlow,
        Trouble::TooLong => Text::AnnouncementPostLong,
        Trouble::Unreachable => Text::AnnouncementPostDown,
        Trouble::Other => Text::AnnouncementPostOther,
    }
}

fn mastodon_section(ui: &Ui, saved: Option<&str>, problems: &[Problem]) -> Markup {
    html! {
        p { (ui.t(Text::MastodonIntro)) }
        @if let Some(address) = saved {
            (labelled_value(ui, Text::MastodonSetUp, address))
            (button_with_value(ui, ADMIN_ANNOUNCEMENTS_MASTODON, "do", "remove", Text::MastodonRemoveButton, None))
        }
        form method="post" action=(ADMIN_ANNOUNCEMENTS_MASTODON) novalidate {
            (hidden_field("do", "save"))
            (text_field(ui, &TextField {
                name: "address",
                label: Text::MastodonAddressLabel,
                hint: Some(Text::MastodonAddressHint),
                value: saved.unwrap_or(""),
                problem: problem_for(problems, "address"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (text_field(ui, &TextField {
                name: "token",
                label: Text::MastodonKeyLabel,
                hint: Some(Text::MastodonKeyHint),
                value: "",
                problem: problem_for(problems, "token"),
                autocomplete: "off",
                input: if saved.is_some() { InputKind::SavedPassword } else { InputKind::Password },
            }))
            (submit_button(ui, Text::MastodonSaveButton))
        }
    }
}

fn new_form(
    ui: &Ui,
    form: &Form,
    groups: &[GroupInfo],
    problems: &[Problem],
    mastodon_set_up: bool,
) -> Markup {
    let kind = if form.kind == "warning" {
        "warning"
    } else {
        "information"
    };
    let who = match form.who.as_str() {
        "signed_in" => "signed_in",
        "groups" => "groups",
        _ => "everyone",
    };
    let message_problem = problem_for(problems, "message");
    let zone = ui
        .time_zone
        .iana_name()
        .unwrap_or(crate::auth::DEFAULT_TIME_ZONE)
        .to_string();
    html! {
        form method="post" action=(ADMIN_ANNOUNCEMENTS) novalidate {
            div.field.field-has-problem[message_problem.is_some()] {
                label.label for="message" { (ui.t(Text::AnnouncementMessageLabel)) }
                p.hint #message-hint { (ui.t(Text::AnnouncementMessageHint { max: MAX_MESSAGE_CHARS })) }
                @if let Some(problem) = message_problem {
                    (field_problem(ui, Some("message-problem"), problem))
                }
                textarea.text-input #message name="message" rows="3" maxlength=(MAX_MESSAGE_CHARS * 4)
                    aria-describedby="message-hint" { (form.message) }
            }
            // Labels without colons (#201); "only these groups" only when
            // there are groups to tick.
            (choices(ui, "kind", Text::AnnouncementKindLegend, &[
                Choice { value: "information", label: Text::NoticeKindInformation },
                Choice { value: "warning", label: Text::NoticeKindWarning },
            ], kind))
            @if groups.is_empty() {
                (choices(ui, "who", Text::AnnouncementWhoLegend, &[
                    Choice { value: "everyone", label: Text::AnnouncementWhoEveryone },
                    Choice { value: "signed_in", label: Text::AnnouncementWhoSignedIn },
                ], who))
            } @else {
                (choices(ui, "who", Text::AnnouncementWhoLegend, &[
                    Choice { value: "everyone", label: Text::AnnouncementWhoEveryone },
                    Choice { value: "signed_in", label: Text::AnnouncementWhoSignedIn },
                    Choice { value: "groups", label: Text::AnnouncementWhoGroups },
                ], who))
                (checkboxes(ui, "group", Text::GroupsLegend, &group_boxes(groups, &form.groups_ticked), Text::NoGroupsToChoose))
            }
            p.hint { (ui.t_with(Text::AnnouncementTimesHint, &zone)) }
            (text_field(ui, &TextField {
                name: "start",
                label: Text::AnnouncementStartLabel,
                hint: Some(Text::AnnouncementStartHint),
                value: &form.start,
                problem: problem_for(problems, "start"),
                autocomplete: "off",
                input: InputKind::DateTime,
            }))
            (text_field(ui, &TextField {
                name: "end",
                label: Text::AnnouncementEndLabel,
                hint: Some(Text::AnnouncementEndHint { days: MAX_DAYS_AHEAD }),
                value: &form.end,
                problem: problem_for(problems, "end"),
                autocomplete: "off",
                input: InputKind::DateTime,
            }))
            @if mastodon_set_up {
                @if let Some(problem) = problem_for(problems, "mastodon") {
                    (field_problem(ui, Some("mastodon-problem"), problem))
                }
                (checkbox_field(ui, &CheckboxField {
                    name: "mastodon",
                    label: Text::AnnouncementMastodonTick,
                    hint: Some(Text::AnnouncementMastodonHint),
                    checked: form.mastodon,
                }))
            }
            (submit_button(ui, Text::AnnouncementPostButton))
        }
    }
}

/// `POST /admin/announcements`.
pub async fn add(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let form = Form::from_answers(&answers);
    let ui = Ui::current();
    let at = now();
    let mut problems = Vec::new();

    let start = if form.start.trim().is_empty() {
        None
    } else if let Some(start) = parse_local(&form.start, &ui.time_zone) {
        Some(start)
    } else {
        problems.push(Problem {
            field: "start",
            text: Text::AnnouncementNotADate,
        });
        None
    };
    let end = if form.end.trim().is_empty() {
        None
    } else if let Some(end) = parse_local(&form.end, &ui.time_zone) {
        Some(end)
    } else {
        problems.push(Problem {
            field: "end",
            text: Text::AnnouncementNotADate,
        });
        None
    };
    let audience = match form.who.as_str() {
        "signed_in" => Audience::SignedIn,
        "groups" => Audience::Groups(form.groups_ticked.clone()),
        // Anything else is the narrowest-but-sensible default the form shows.
        _ => Audience::Everyone,
    };
    // A banner for groups with no group ticked would reach nobody.
    if form.who == "groups" && form.groups_ticked.is_empty() {
        problems.push(Problem {
            field: "who",
            text: Text::AnnouncementNoGroups,
        });
    }
    let new = NewAnnouncement {
        message: form.message.clone(),
        kind: Kind::from_key(&form.kind).unwrap_or(Kind::Information),
        audience,
        starts_at: start,
        ends_at: end,
    };
    // A post on Mastodon is public: never for a notice only some can see.
    if form.mastodon && !matches!(new.audience, Audience::Everyone) {
        problems.push(Problem {
            field: "mastodon",
            text: Text::AnnouncementMastodonNotPublic,
        });
    }
    // A date that couldn't be read is already a problem; it isn't also
    // reported as missing.
    let bad_end = problems.iter().any(|problem| problem.field == "end");
    if let Err(refused) = crate::announcements::check(&new, at) {
        problems.extend(
            refused
                .into_iter()
                .filter_map(|refused| problem_for_refusal(refused, bad_end)),
        );
    }
    if problems.is_empty() {
        match context.announcements().add(&who, new, at).await {
            Err(error) => return server_error(error),
            Ok(Ok((number, message))) => {
                let mut notice = "made".to_string();
                if form.mastodon {
                    notice = post_on_mastodon(&who, &context, number, &message, at).await;
                }
                if let Err(error) = context
                    .state
                    .auth
                    .log_admin_change(
                        &who,
                        Event::AnnouncementMade,
                        Some(message),
                        context.from,
                        at,
                    )
                    .await
                {
                    crate::mail::log_not_logged(&error);
                }
                return redirect(&crate::mastodon::words::with_notice(
                    ADMIN_ANNOUNCEMENTS,
                    &notice,
                ));
            }
            Ok(Err(refused)) => {
                problems.extend(
                    refused
                        .into_iter()
                        .filter_map(|refused| problem_for_refusal(refused, false)),
                );
            }
        }
    }
    render(&who, &context, &form, None, &problems).await
}

fn problem_for_refusal(refused: Refused, bad_end: bool) -> Option<Problem> {
    let (field, text) = match refused {
        Refused::MessageMissing => ("message", Text::AnnouncementMessageMissing),
        Refused::MessageTooLong => (
            "message",
            Text::AnnouncementMessageTooLong {
                max: MAX_MESSAGE_CHARS,
            },
        ),
        Refused::EndMissing if bad_end => return None,
        Refused::EndMissing => ("end", Text::AnnouncementEndMissing),
        Refused::EndInThePast => ("end", Text::AnnouncementEndInThePast),
        Refused::EndTooFar => (
            "end",
            Text::AnnouncementEndTooFar {
                days: MAX_DAYS_AHEAD,
            },
        ),
        Refused::EndBeforeStart => ("end", Text::AnnouncementEndBeforeStart),
        Refused::TooMany => ("message", Text::AnnouncementTooMany { max: MAX_AT_ONCE }),
    };
    Some(Problem { field, text })
}

fn id_from(answers: &FormAnswers) -> Option<i64> {
    answer(answers, "id").parse().ok()
}

/// `POST /admin/announcements/end`.
pub async fn end(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = id_from(&answers) else {
        return redirect(ADMIN_ANNOUNCEMENTS);
    };
    let at = now();
    match context.announcements().end(id, at).await {
        Err(error) => server_error(error),
        Ok(None) => redirect(ADMIN_ANNOUNCEMENTS),
        Ok(Some(message)) => {
            if let Err(error) = context
                .state
                .auth
                .log_admin_change(
                    &who,
                    Event::AnnouncementEnded,
                    Some(message),
                    context.from,
                    at,
                )
                .await
            {
                crate::mail::log_not_logged(&error);
            }
            redirect("/admin/announcements?notice=ended")
        }
    }
}

/// `POST /admin/announcements/delete`.
pub async fn delete(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = id_from(&answers) else {
        return redirect(ADMIN_ANNOUNCEMENTS);
    };
    match context.announcements().delete(id).await {
        Err(error) => server_error(error),
        Ok(None) => redirect(ADMIN_ANNOUNCEMENTS),
        Ok(Some(message)) => {
            if let Err(error) = context
                .state
                .auth
                .log_admin_change(
                    &who,
                    Event::AnnouncementDeleted,
                    Some(message),
                    context.from,
                    now(),
                )
                .await
            {
                crate::mail::log_not_logged(&error);
            }
            redirect("/admin/announcements?notice=deleted")
        }
    }
}

/// Posts the notice on Mastodon (the box was ticked) and logs how it went.
/// The notice is up whatever happens. Gives the page's `notice` word.
async fn post_on_mastodon(
    who: &AdminSession,
    context: &Context,
    number: i64,
    message: &str,
    at: i64,
) -> String {
    let sealer = context.state.auth.git_sealer();
    let poster = context
        .state
        .db
        .read(move |db| crate::mastodon::opened(db, &sealer))
        .await
        .ok()
        .flatten();
    let result = match poster {
        None => Err(Trouble::Key),
        Some(poster) => {
            let once = crate::mastodon::once(number, at);
            crate::mastodon::post(&poster, message, &once).await
        }
    };
    let (event, after, notice) = match result {
        Ok(_) => (
            Event::MastodonPosted,
            message.to_string(),
            "posted".to_string(),
        ),
        Err(trouble) => (
            Event::MastodonPostFailed,
            crate::mastodon::words::code_and_message(trouble.code(), message),
            format!("post_{}", trouble.code()),
        ),
    };
    if let Err(error) = context
        .state
        .auth
        .log_admin_change(who, event, Some(after), context.from, at)
        .await
    {
        crate::mail::log_not_logged(&error);
    }
    notice
}

/// `POST /admin/announcements/mastodon`: save or forget the server and key.
/// The Admin only, with two-step, like the Forgejo connection: the key posts
/// as the Admin's account (security review, 2026-12-14).
pub async fn mastodon(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if !crate::web::pages::common::is_owner(&context, who.account_id()).await {
        return crate::web::pages::common::owner_only(ADMIN_ANNOUNCEMENTS);
    }
    let who = who.as_admin();
    let at = now();
    let what = if answer(&answers, "do") == "remove" {
        if let Err(error) = context
            .state
            .db
            .call(|db| crate::mastodon::remove(db))
            .await
        {
            return server_error(AuthError::Db(error));
        }
        ("mastodon_removed", "removed".to_string())
    } else {
        let mut problems = Vec::new();
        let base = crate::mastodon::clean_address(answer(&answers, "address"));
        if base.is_none() {
            problems.push(Problem {
                field: "address",
                text: Text::MastodonAddressProblem,
            });
        }
        let token = answer(&answers, "token").trim().to_string();
        if token.is_empty() {
            problems.push(Problem {
                field: "token",
                text: Text::MastodonKeyMissing,
            });
        }
        let Some(base) = base.filter(|_| problems.is_empty()) else {
            return render(&who, &context, &Form::default(), None, &problems).await;
        };
        let (sealer, shown) = (context.state.auth.git_sealer(), base.clone());
        match context
            .state
            .db
            .call(move |db| crate::mastodon::save(db, &sealer, &shown, &token, at))
            .await
        {
            Ok(true) => {}
            Ok(false) => return server_error(AuthError::Random),
            Err(error) => return server_error(AuthError::Db(error)),
        }
        ("mastodon_saved", crate::mastodon::words::set_to(&base))
    };
    if let Err(error) = context
        .state
        .auth
        .log_admin_change(&who, Event::MastodonChanged, Some(what.1), context.from, at)
        .await
    {
        crate::mail::log_not_logged(&error);
    }
    redirect(&crate::mastodon::words::with_notice(
        ADMIN_ANNOUNCEMENTS,
        what.0,
    ))
}
