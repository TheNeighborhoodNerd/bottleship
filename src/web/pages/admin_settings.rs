//! Settings, General (roadmap step 6, f10): the time zone, how long the
//! activity log keeps entries, the sign-in message, the "page not found"
//! page, new-version checks and whether app icons may be downloaded. The
//! name and logo moved to Branding (step 24).

use axum::response::Response;
use maud::html;

use crate::auth::{
    ACTIVITY_DAY_CHOICES, AdminSession, MAX_SIGN_IN_MESSAGE_CHARS, SITE_DESCRIPTION_MAX,
    SITE_NAME_MAX, SettingsRefused, SiteSettings, time_zones,
};
use crate::updates::{AddressRefused, Settings as UpdateSettings, Status as UpdateStatus};
use crate::web::clock::Moment;
use crate::web::pages::common::{
    ADMIN_SETTINGS, ADMIN_SETTINGS_ICONS, ADMIN_SETTINGS_UPDATES, ADMIN_SETTINGS_UPDATES_CHECK,
    ADMIN_SIGN_IN_MESSAGE, answer, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    GroupedSelect, InputKind, NoticeKind, Problem, TextField, Ui, field_problem, grouped_select,
    labelled_value, notice, page, problem_list, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// Everything the Settings page shows besides the problems.
struct View {
    settings: SiteSettings,
    /// What is saved now, for the summaries: `settings` may be what was
    /// typed and refused.
    saved: SiteSettings,
    sign_in_message: String,
    saved_sign_in_message: String,
    icon_downloads: bool,
    whats_new: bool,
    updates: UpdatesPart,
}

async fn view_of(
    _who: &AdminSession,
    context: &Context,
    settings: Option<SiteSettings>,
    sign_in_message: Option<String>,
) -> Result<View, crate::auth::AuthError> {
    let auth = &context.state.auth;
    let saved = auth.site_settings().await?;
    let saved_sign_in_message = auth.sign_in_message().await?;
    let settings = settings.unwrap_or_else(|| saved.clone());
    let sign_in_message = sign_in_message.unwrap_or_else(|| saved_sign_in_message.clone());
    Ok(View {
        settings,
        saved,
        sign_in_message,
        saved_sign_in_message,
        icon_downloads: auth.icon_downloads_on().await?,
        whats_new: auth.whats_new_on().await?,
        updates: updates_part(context, None).await?,
    })
}

/// What the "Check for new versions" part of the page shows.
struct UpdatesPart {
    settings: UpdateSettings,
    status: UpdateStatus,
    /// What was typed in the address box when it was refused.
    typed: Option<String>,
    problem: Option<Text>,
}

async fn updates_part(
    context: &Context,
    refused: Option<(String, AddressRefused)>,
) -> Result<UpdatesPart, crate::auth::AuthError> {
    let settings = context.state.updates.settings().await?;
    let status = context.state.updates.status().await?;
    Ok(UpdatesPart {
        settings,
        status,
        typed: refused.as_ref().map(|(typed, _)| typed.clone()),
        problem: refused.map(|(_, refused)| match refused {
            AddressRefused::NotHttps => Text::UpdatesAddressNotHttps,
            AddressRefused::Odd => Text::UpdatesAddressOdd,
        }),
    })
}

/// `POST /admin/settings/updates`: the check for new Bottleship versions.
pub async fn save_updates(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let enabled = answers.get("update_check") == Some("on");
    let address = answer(&answers, "update_address").to_string();
    let saved = match context
        .state
        .updates
        .save_settings(&who, enabled, &address)
        .await
    {
        Err(error) => return server_error(error),
        Ok(saved) => saved,
    };
    match saved {
        Ok(settings) => {
            let after = if settings.enabled {
                settings.address
            } else {
                "off".to_string()
            };
            if let Err(error) = context
                .state
                .auth
                .log_admin_change(
                    &who,
                    crate::auth::Event::UpdateSettingsChanged,
                    Some(after),
                    context.from,
                    now(),
                )
                .await
            {
                crate::mail::log_not_logged(&error);
            }
            redirect("/admin/settings?notice=updates_saved#updates-heading")
        }
        Err(refused) => {
            let mut view = match view_of(&who, &context, None, None).await {
                Err(error) => return server_error(error),
                Ok(view) => view,
            };
            view.updates = match updates_part(&context, Some((address, refused))).await {
                Err(error) => return server_error(error),
                Ok(part) => part,
            };
            let problems = [Problem {
                field: "update_address",
                text: view.updates.problem.unwrap_or(Text::UpdatesAddressOdd),
            }];
            form(&Ui::current(), &view, None, &problems)
        }
    }
}

/// `POST /admin/settings/updates/check`: ask now.
pub async fn check_updates(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, .. } = posted;
    match context.state.updates.check_now(now()).await {
        Ok(_) => redirect("/admin/settings?notice=updates_checked#updates-heading"),
        Err(_) => redirect("/admin/settings?notice=updates_check_failed#updates-heading"),
    }
}

/// `POST /admin/updates/hide`: hides the new-version notice on the admin
/// home until the next version after the one it names.
pub async fn hide_update(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, .. } = posted;
    match context.state.updates.hide_notice().await {
        Ok(()) => redirect(crate::web::pages::common::ADMIN_HOME),
        Err(error) => server_error(error),
    }
}

/// `GET /admin/settings`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let view = match view_of(&who, &context, None, None).await {
        Err(error) => return server_error(error),
        Ok(view) => view,
    };
    let saved = match context.query.get("notice") {
        Some("saved") => Some(Text::SettingsSavedNotice),
        Some("message_saved") => Some(Text::SignInMessageSavedNotice),
        Some("icons_saved") => Some(Text::IconDownloadsSavedNotice),
        Some("whats_new_saved") => Some(Text::WhatsNewSiteSavedNotice),
        Some("updates_saved") => Some(Text::UpdatesSavedNotice),
        Some("updates_checked") => Some(Text::UpdatesCheckedNotice),
        Some("updates_check_failed") => Some(Text::UpdatesCheckFailedNotice),
        _ => None,
    };
    form(&Ui::current(), &view, saved, &[])
}

/// `POST /admin/settings/icons`: turns downloads of app icons on or off.
pub async fn save_icon_downloads(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let on = answers.get("icon_downloads") == Some("on");
    match context
        .state
        .auth
        .set_icon_downloads(&who, on, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect("/admin/settings?notice=icons_saved#icons-heading"),
    }
}

/// `POST /admin/settings/sign-in-message`: the admin's message on the
/// sign-in screen. Plain text in the page format; at most
/// [`MAX_SIGN_IN_MESSAGE_CHARS`].
pub async fn save_sign_in_message(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let message = answer(&answers, "sign_in_message")
        .replace("\r\n", "\n")
        .trim()
        .to_string();
    if message.chars().count() > MAX_SIGN_IN_MESSAGE_CHARS {
        let view = match view_of(&who, &context, None, Some(message)).await {
            Err(error) => return server_error(error),
            Ok(view) => view,
        };
        let problems = [Problem {
            field: "sign_in_message",
            text: Text::SignInMessageTooLong {
                max: MAX_SIGN_IN_MESSAGE_CHARS,
            },
        }];
        return form(&Ui::current(), &view, None, &problems);
    }
    match context
        .state
        .auth
        .set_sign_in_message(&who, message, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect("/admin/settings?notice=message_saved#sign-in-message-heading"),
    }
}

/// `POST /admin/settings`.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    // The name moved to Branding. A form that still sends one is honoured;
    // one that doesn't keeps the name already saved.
    let site_name = match answers.get("site_name") {
        Some(name) => name.to_string(),
        None => match context.state.auth.site_settings().await {
            Err(error) => return server_error(error),
            Ok(current) => current.site_name,
        },
    };
    // A missing or odd number becomes 0, which the back end refuses with a
    // proper problem rather than a broken page.
    let activity_days = answer(&answers, "activity_days")
        .parse::<i64>()
        .unwrap_or(0);
    let wanted = SiteSettings {
        site_name,
        // A form without a description box (made by hand, or from an
        // older page) keeps the one already written.
        description: answers
            .get("site_description")
            .map_or_else(String::new, str::to_string),
        activity_days,
        time_zone: answer(&answers, "time_zone").to_string(),
    };
    // A form without a time zone (made by hand, or from an older page)
    // keeps the one already chosen.
    let wanted = if wanted.time_zone.is_empty() || answers.get("site_description").is_none() {
        match context.state.auth.site_settings().await {
            Err(error) => return server_error(error),
            Ok(current) => SiteSettings {
                time_zone: if wanted.time_zone.is_empty() {
                    current.time_zone
                } else {
                    wanted.time_zone
                },
                description: if answers.get("site_description").is_none() {
                    current.description
                } else {
                    wanted.description
                },
                ..wanted
            },
        }
    } else {
        wanted
    };
    let outcome = context
        .state
        .auth
        .change_settings(&who, wanted.clone(), context.from, now())
        .await;
    match outcome {
        Err(error) => server_error(error),
        Ok(Ok(())) => redirect("/admin/settings?notice=saved"),
        Ok(Err(refused)) => {
            let problems: Vec<Problem> = refused
                .into_iter()
                .map(|refused| match refused {
                    SettingsRefused::SiteNameMissing => Problem {
                        field: "site_name",
                        text: Text::SiteNameMissing,
                    },
                    SettingsRefused::SiteNameTooLong => Problem {
                        field: "site_name",
                        text: Text::SiteNameTooLong { max: SITE_NAME_MAX },
                    },
                    SettingsRefused::SiteNameTaken => Problem {
                        field: "site_name",
                        text: Text::SiteNameTaken,
                    },
                    SettingsRefused::DescriptionTooLong => Problem {
                        field: "site_description",
                        text: Text::SiteDescriptionTooLong {
                            max: SITE_DESCRIPTION_MAX,
                        },
                    },
                    SettingsRefused::ActivityDaysNotAChoice => Problem {
                        field: "activity_days",
                        text: Text::ActivityDaysNotAChoice,
                    },
                    SettingsRefused::TimeZoneNotKnown => Problem {
                        field: "time_zone",
                        text: Text::TimeZoneNotKnown,
                    },
                })
                .collect();
            let view = match view_of(&who, &context, Some(wanted), None).await {
                Err(error) => return server_error(error),
                Ok(view) => view,
            };
            form(&Ui::current(), &view, None, &problems)
        }
    }
}

fn form(ui: &Ui, view: &View, saved: Option<Text>, problems: &[Problem]) -> Response {
    let settings = &view.settings;
    let sign_in_message = view.sign_in_message.as_str();
    let activity_days = settings.activity_days;
    let days_problem = problem_for(problems, "activity_days");
    let zone_problem = problem_for(problems, "time_zone");
    let main = html! {
        (problem_list(ui, problems))
        (crate::web::ui::page_head(ui, &ui.t(Text::SettingsTitle), crate::web::ui::PageHead::lead(ui.t(Text::SettingsIntro))))
        @if let Some(saved) = saved {
            (notice(ui, NoticeKind::Done, saved))
        }
        (crate::web::ui::section(ui, "basics-heading", Text::SettingsBasicsHeading, None, html! {
        (crate::web::ui::change_fold(ui, html! {
            (ui.t_with(Text::SettingsNowTimeZone, &view.saved.time_zone))
            br;
            (ui.t(Text::ActivityDaysLegend)) (' ') (ui.t(Text::ActivityDaysChoice { days: view.saved.activity_days }))
        }, problem_for(problems, "site_description").is_some() || days_problem.is_some() || zone_problem.is_some(), html! {
        form method="post" action=(ADMIN_SETTINGS) novalidate {
            (text_field(ui, &TextField {
                name: "site_description",
                label: Text::SiteDescriptionLabel,
                hint: Some(Text::SiteDescriptionHint { max: SITE_DESCRIPTION_MAX }),
                value: &settings.description,
                problem: problem_for(problems, "site_description"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            // The choices are numbers, so they are drawn here rather than
            // with `choices` (whose values are fixed words). The fieldset's
            // id lets the problem list link to it.
            fieldset.field.field-has-problem[days_problem.is_some()] id="activity_days" {
                legend.label { (ui.t(Text::ActivityDaysLegend)) }
                @if let Some(problem) = days_problem {
                    (field_problem(ui, None, problem))
                }
                div.choices {
                    @for days in ACTIVITY_DAY_CHOICES {
                        @let id = format!("activity_days-{days}");
                        div.choice {
                            input type="radio" id=(id) name="activity_days" value=(days)
                                checked[days == activity_days];
                            label for=(id) { (ui.t(Text::ActivityDaysChoice { days })) }
                        }
                    }
                }
            }
            (grouped_select(ui, &GroupedSelect {
                name: "time_zone",
                label: Text::TimeZoneLabel,
                hint: Text::TimeZoneHint,
                options: &time_zones(),
                chosen: &settings.time_zone,
                problem: zone_problem,
            }))
            (submit_button(ui, Text::SaveSettingsButton))
        }
        }))
        }))

        (crate::web::ui::section(ui, "icons-heading", Text::IconDownloadsHeading, Some(html! { (ui.t(Text::IconDownloadsIntro)) }), html! {
            (crate::web::ui::change_fold(ui, html! { (ui.t(if view.icon_downloads { Text::SettingsNowOn } else { Text::SettingsNowOff })) }, false, html! {
            form method="post" action=(ADMIN_SETTINGS_ICONS) novalidate {
                fieldset.field {
                    legend.label { (ui.t(Text::IconDownloadsHeading)) }
                    div.choices {
                        div.choice {
                            input type="checkbox" id="icon_downloads" name="icon_downloads" value="on"
                                checked[view.icon_downloads];
                            label for="icon_downloads" { (ui.t(Text::IconDownloadsLabel)) }
                        }
                    }
                }
                (submit_button(ui, Text::IconDownloadsSaveButton))
            }
            }))
        }))

        (super::whats_new::site_section(ui, view.whats_new))

        (crate::web::ui::section(ui, "sign-in-message-heading", Text::SignInMessageHeading, Some(html! { (ui.t(Text::SignInMessageLead)) }), html! {
            (crate::web::ui::how(ui, html! { (ui.t(Text::SignInMessageIntro)) }))
            (crate::web::ui::change_fold(ui, html! { (ui.t(if view.saved_sign_in_message.trim().is_empty() { Text::SettingsNowMessageNone } else { Text::SettingsNowMessageSet })) }, problem_for(problems, "sign_in_message").is_some(), html! {
            form method="post" action=(ADMIN_SIGN_IN_MESSAGE) novalidate {
                div.field.field-has-problem[problem_for(problems, "sign_in_message").is_some()] {
                    label.label for="sign_in_message" { (ui.t(Text::SignInMessageLabel)) }
                    p.hint #sign_in_message-hint { (ui.t(Text::SignInMessageHint { max: MAX_SIGN_IN_MESSAGE_CHARS })) }
                    @if let Some(problem) = problem_for(problems, "sign_in_message") {
                        (field_problem(ui, Some("sign_in_message"), problem))
                    }
                    textarea.text-input #sign_in_message name="sign_in_message" rows="8"
                        aria-describedby="sign_in_message-hint" { (sign_in_message) }
                }
                (submit_button(ui, Text::SaveSignInMessageButton))
            }
            }))
        }))

        (updates_section(ui, &view.updates, problems))
    };
    page(ui, Text::SettingsTitle, !problems.is_empty(), main)
}

/// "Check for new versions": on by default, with the address it asks, and
/// how the last check went.
fn updates_section(ui: &Ui, part: &UpdatesPart, problems: &[Problem]) -> maud::Markup {
    let address = part.typed.as_deref().unwrap_or(&part.settings.address);
    let when = part
        .status
        .last_checked
        .map(|at| Moment::in_zone(at, &ui.time_zone).shown);
    crate::web::ui::section(
        ui,
        "updates-heading",
        Text::UpdatesHeading,
        Some(html! { (ui.t(Text::UpdatesIntro)) }),
        html! {
            (crate::web::ui::change_fold(ui, html! { (ui.t(if part.settings.enabled { Text::SettingsNowOn } else { Text::SettingsNowOff })) }, problem_for(problems, "update_address").is_some(), html! {
            form method="post" action=(ADMIN_SETTINGS_UPDATES) novalidate {
                fieldset.field {
                    legend.label { (ui.t(Text::UpdatesLegend)) }
                    div.choices {
                        div.choice {
                            input type="checkbox" id="update_check" name="update_check" value="on"
                                checked[part.settings.enabled];
                            label for="update_check" { (ui.t(Text::UpdatesSwitchLabel)) }
                        }
                    }
                }
                (text_field(ui, &TextField {
                    name: "update_address",
                    label: Text::UpdatesAddressLabel,
                    hint: Some(Text::UpdatesAddressHint),
                    value: address,
                    problem: problem_for(problems, "update_address"),
                    autocomplete: "off",
                    input: InputKind::Username,
                }))
                (submit_button(ui, Text::SaveUpdatesButton))
            }
            }))
            @if part.settings.enabled {
                @match &when {
                    Some(when) => {
                        (labelled_value(ui, Text::UpdatesLastChecked, when))
                        @if !part.status.last_ok {
                            // A failure is a notice with its word, not plain text (#234).
                            (notice(ui, NoticeKind::Important, Text::UpdatesLastFailed))
                        }
                    }
                    None => { p { (ui.t(Text::UpdatesNeverChecked)) } }
                }
                @if let Some(latest) = &part.status.latest {
                    (labelled_value(ui, Text::UpdatesNewestKnown, &latest.tag))
                }
                form method="post" action=(ADMIN_SETTINGS_UPDATES_CHECK) {
                    (secondary_button(ui, Text::UpdatesCheckNowButton, None))
                }
            } @else {
                p { (ui.t(Text::UpdatesOffNote)) }
            }
        },
    )
}
