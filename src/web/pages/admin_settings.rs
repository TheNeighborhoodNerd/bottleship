//! Settings, General (roadmap step 6, f10): the time zone, how long the
//! activity log keeps entries, the sign-in message, the "page not found"
//! page, new-version checks and whether app icons may be downloaded. The
//! name and logo moved to Branding (step 24).

use axum::response::Response;
use maud::html;

use crate::auth::{
    ACTIVITY_DAY_CHOICES, AdminSession, MAX_SIGN_IN_MESSAGE_CHARS, PersonalLook,
    SITE_DESCRIPTION_MAX, SITE_NAME_MAX, SettingsRefused, SiteSettings, time_zones,
};
use crate::updates::{AddressRefused, Settings as UpdateSettings, Status as UpdateStatus};
use crate::web::clock::Moment;
use crate::web::pages::common::{
    ADMIN_SETTINGS, ADMIN_SETTINGS_UPDATES_CHECK, ADMIN_VISITS, answer, problem_for, redirect,
    server_error,
};
use crate::web::pages::own_look;
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Problem, Ui, notice, page, problem_list, secondary_button};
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
    /// The optional extras, and whether this login may change them (they
    /// need a second step, as before).
    features: crate::features::Features,
    two_step: bool,
    /// The signed-in admin's own look: theirs alone, not a site setting.
    own: Own,
}

/// A person's own look, as saved or as typed.
struct Own {
    look: PersonalLook,
    /// `None`: the site's colour set.
    set: Option<String>,
}

/// What the form says in `shown` when it has the group for [`Own`], so a form
/// without it never turns a person's choices off.
const OWN_SHOWN: &str = "own_look";

async fn view_of(
    who: &AdminSession,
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
        features: crate::features::Features::load(&context.state.db)
            .await
            .map_err(crate::auth::AuthError::Db)?,
        two_step: matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_))),
        own: Own {
            look: auth.personal_look(who.account_id()).await?,
            set: auth.personal_colour_set(who.account_id()).await?,
        },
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

/// `POST /admin/settings`: every setting on the page at once (#524). All of
/// it is checked first; if anything is wrong nothing is saved and everything
/// typed stays. Then only what changed is written (and logged), and a
/// switch that wasn't on the form is left alone.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    use crate::web::settings_rows::switch_value;
    let Posted { context, answers } = posted;
    let current = match view_of(&who, &context, None, None).await {
        Err(error) => return server_error(error),
        Ok(view) => view,
    };
    let extras = crate::features::Features {
        security: switch_value(&answers, "security").unwrap_or(current.features.security),
        metrics: switch_value(&answers, "metrics").unwrap_or(current.features.metrics),
        git: switch_value(&answers, "git").unwrap_or(current.features.git),
        contact: switch_value(&answers, "contact").unwrap_or(current.features.contact),
        visits: switch_value(&answers, "visits").unwrap_or(current.features.visits),
    };
    let text_or = |name: &str, kept: &str| -> String {
        answers
            .get(name)
            .map_or_else(|| kept.to_string(), str::to_string)
    };
    let wanted = SiteSettings {
        // The name lives on Branding; a form that still sends one is honoured.
        site_name: text_or("site_name", &current.saved.site_name),
        description: text_or("site_description", &current.saved.description),
        activity_days: answers
            .get("activity_days")
            .map_or(current.saved.activity_days, |days| {
                days.parse().unwrap_or(0)
            }),
        time_zone: text_or("time_zone", &current.saved.time_zone),
    };
    let message = answers.get("sign_in_message").map_or_else(
        || current.saved_sign_in_message.clone(),
        |text| text.replace("\r\n", "\n").trim().to_string(),
    );
    let icons = switch_value(&answers, "icon_downloads").unwrap_or(current.icon_downloads);
    let whats_new = switch_value(&answers, "whats_new").unwrap_or(current.whats_new);
    let check_on =
        switch_value(&answers, "update_check").unwrap_or(current.updates.settings.enabled);
    let address = text_or("update_address", &current.updates.settings.address);
    let own_shown = answers.all("shown").any(|shown| shown == OWN_SHOWN);
    let own_look = if own_shown {
        own_look::read(&answers)
    } else {
        current.own.look
    };
    // A set the live theme hasn't got (another theme was applied while this
    // page was open) leaves the choice as it is; the rest is saved.
    let own_set = answers
        .get("colour_set")
        .filter(|_| own_shown)
        .and_then(|wanted| own_look::colour_set_of(wanted).ok())
        .unwrap_or_else(|| current.own.set.clone());
    let own = Own {
        look: own_look,
        set: own_set,
    };

    let mut problems: Vec<Problem> = Vec::new();
    if wanted.site_name.trim().is_empty() {
        problems.push(refusal_problem(SettingsRefused::SiteNameMissing));
    } else if wanted.site_name.trim().chars().count() > SITE_NAME_MAX {
        problems.push(refusal_problem(SettingsRefused::SiteNameTooLong));
    }
    if wanted.description.chars().count() > SITE_DESCRIPTION_MAX {
        problems.push(Problem {
            field: "site_description",
            text: Text::SiteDescriptionTooLong {
                max: SITE_DESCRIPTION_MAX,
            },
        });
    }
    if message.chars().count() > MAX_SIGN_IN_MESSAGE_CHARS {
        problems.push(Problem {
            field: "sign_in_message",
            text: Text::SignInMessageTooLong {
                max: MAX_SIGN_IN_MESSAGE_CHARS,
            },
        });
    }
    if crate::auth::time_zone(&wanted.time_zone).is_none() {
        problems.push(Problem {
            field: "time_zone",
            text: Text::TimeZoneNotKnown,
        });
    }
    if !ACTIVITY_DAY_CHOICES.contains(&wanted.activity_days) {
        problems.push(Problem {
            field: "activity_days",
            text: Text::ActivityDaysNotAChoice,
        });
    }
    let typed_address = (address != current.updates.settings.address).then(|| address.clone());
    if let Err(refused) = crate::updates::check_address(&address) {
        problems.push(Problem {
            field: "update_address",
            text: match refused {
                AddressRefused::NotHttps => Text::UpdatesAddressNotHttps,
                AddressRefused::Odd => Text::UpdatesAddressOdd,
            },
        });
    }
    if !problems.is_empty() {
        let mut view = current;
        view.settings = wanted;
        view.sign_in_message = message;
        view.icon_downloads = icons;
        view.whats_new = whats_new;
        view.features = extras;
        view.updates.settings.enabled = check_on;
        view.updates.typed = typed_address.or(Some(address));
        view.own = own;
        return form(&Ui::current(), &view, None, &problems);
    }

    let (auth, from, at) = (&context.state.auth, context.from, now());
    // Only what changed is written, so "save" with nothing changed logs nothing.
    let done: Result<Result<(), Vec<SettingsRefused>>, crate::auth::AuthError> = async {
        if wanted != current.saved
            && let Err(refused) = auth.change_settings(&who, wanted.clone(), from, at).await?
        {
            // First to be written, so a refusal leaves everything else unsaved.
            return Ok(Err(refused));
        }
        if message != current.saved_sign_in_message {
            auth.set_sign_in_message(&who, message.clone(), from, at)
                .await?;
        }
        if icons != current.icon_downloads {
            auth.set_icon_downloads(&who, icons, from, at).await?;
        }
        if whats_new != current.whats_new {
            auth.set_whats_new_on(&who, whats_new, from, at).await?;
        }
        if (check_on != current.updates.settings.enabled
            || address != current.updates.settings.address)
            && let Ok(saved) = context
                .state
                .updates
                .save_settings(&who, check_on, &address)
                .await?
        {
            {
                let after = if saved.enabled {
                    saved.address
                } else {
                    "off".to_string()
                };
                if let Err(error) = auth
                    .log_admin_change(
                        &who,
                        crate::auth::Event::UpdateSettingsChanged,
                        Some(after),
                        from,
                        at,
                    )
                    .await
                {
                    crate::mail::log_not_logged(&error);
                }
            }
        }
        // The extras need a second step; without one their switches are
        // locked and not on the form.
        if extras != current.features
            && let Some(crate::auth::Session::TwoStepAdmin(two_step)) = &context.session
        {
            super::admin_features::store(&context, two_step, extras).await?;
        }
        if own.look != current.own.look {
            auth.set_personal_look(&who.as_member(), own.look).await?;
        }
        if own.set != current.own.set {
            auth.set_personal_colour_set(&who.as_member(), own.set.clone())
                .await?;
        }
        Ok(Ok(()))
    }
    .await;
    match done {
        Err(error) => server_error(error),
        Ok(Ok(())) if answers.get("back") == Some("visits") => redirect(ADMIN_VISITS),
        Ok(Ok(())) => redirect("/admin/settings?notice=saved"),
        Ok(Err(refused)) => {
            let problems: Vec<Problem> = refused.into_iter().map(refusal_problem).collect();
            let mut view = current;
            view.settings = wanted;
            view.sign_in_message = message;
            view.icon_downloads = icons;
            view.whats_new = whats_new;
            view.features = extras;
            view.updates.settings.enabled = check_on;
            view.own = own;
            form(&Ui::current(), &view, None, &problems)
        }
    }
}

fn form(ui: &Ui, view: &View, saved: Option<Text>, problems: &[Problem]) -> Response {
    use crate::web::settings_rows::{Row, group, pick, row, save_bar, switch, switch_of};
    let settings = &view.settings;
    let part = &view.updates;
    let address = part.typed.as_deref().unwrap_or(&part.settings.address);
    let when = part
        .status
        .last_checked
        .map(|at| Moment::in_zone(at, &ui.time_zone).shown);
    let problem = |field: &str| problem_for(problems, field);
    let days: Vec<(String, maud::Markup)> = ACTIVITY_DAY_CHOICES
        .iter()
        .map(|days| {
            (
                days.to_string(),
                html! { (ui.t(Text::ActivityDaysChoice { days: *days })) },
            )
        })
        .collect();
    let main = html! {
        (problem_list(ui, problems))
        (crate::web::ui::page_head(ui, &ui.t(Text::SettingsTitle), crate::web::ui::PageHead::lead(ui.t(Text::SettingsIntro))))
        @if let Some(saved) = saved {
            (notice(ui, NoticeKind::Done, saved))
        }
        // Where this Bottleship stands. "Check now" is its own form, so it
        // sits outside the page's one form.
        div.setting-status {
            (crate::web::ui::donate_button(ui, crate::web::ui::DONATE_ADDRESS))
            p {
                strong { (ui.t(Text::GeneralVersionNow)) (' ') (crate::exact_version()) }
                @if part.settings.enabled {
                    @match &when {
                        Some(when) => { (' ') ("·") (' ') (ui.t(Text::UpdatesLastChecked)) (' ') (when) }
                        None => { (' ') ("·") (' ') (ui.t(Text::UpdatesNeverChecked)) }
                    }
                    @if let Some(latest) = &part.status.latest {
                        (' ') ("·") (' ') (ui.t(Text::UpdatesNewestKnown)) (' ') (latest.tag)
                    }
                }
            }
            @if part.settings.enabled && when.is_some() && !part.status.last_ok {
                (notice(ui, NoticeKind::Important, Text::UpdatesLastFailed))
            }
            @if part.settings.enabled {
                form method="post" action=(ADMIN_SETTINGS_UPDATES_CHECK) {
                    (secondary_button(ui, Text::UpdatesCheckNowButton, None))
                }
            } @else {
                p.hint { (ui.t(Text::UpdatesOffNote)) }
            }
        }
        form method="post" action=(ADMIN_SETTINGS) novalidate {
            (group(ui, "site-group", Text::GeneralGroupSite, html! {
                (row(ui, &Row { id: "time_zone", label: Text::TimeZoneLabel, hint: Some(Text::TimeZoneHint), problem: problem("time_zone") },
                    &crate::web::ui::grouped_select_bare("time_zone", &time_zones(), &settings.time_zone)))
                (row(ui, &Row { id: "site_description", label: Text::SiteDescriptionLabel, hint: Some(Text::GeneralDescriptionHint), problem: problem("site_description") },
                    &html! { input.text-input type="text" id="site_description" name="site_description" value=(settings.description) autocomplete="off" aria-describedby="site_description-hint"; }))
                (row(ui, &Row { id: "sign_in_message", label: Text::SignInMessageLabel, hint: Some(Text::GeneralMessageHint), problem: problem("sign_in_message") },
                    &html! { textarea.text-input #sign_in_message name="sign_in_message" rows="4" aria-describedby="sign_in_message-hint" { (view.sign_in_message) } }))
            }))
            (group(ui, "updates-group", Text::GeneralGroupUpdates, html! {
                (row(ui, &Row { id: "update_check", label: Text::GeneralUpdateSwitch, hint: Some(Text::GeneralUpdateSwitchHint), problem: None },
                    &switch(ui, "update_check", part.settings.enabled, false)))
                (row(ui, &Row { id: "whats_new", label: Text::GeneralWhatsNewSwitch, hint: None, problem: None },
                    &switch(ui, "whats_new", view.whats_new, false)))
                details.setting-more open[problem("update_address").is_some()] {
                    summary { (ui.t(Text::SettingsMore)) }
                    (row(ui, &Row { id: "update_address", label: Text::UpdatesAddressLabel, hint: Some(Text::UpdatesAddressHint), problem: problem("update_address") },
                        &html! { input.text-input type="text" id="update_address" name="update_address" value=(address) autocomplete="off" aria-describedby="update_address-hint"; }))
                }
            }))
            (group(ui, "history-group", Text::GeneralGroupHistory, html! {
                (row(ui, &Row { id: "activity_days", label: Text::GeneralActivityLabel, hint: Some(Text::GeneralActivityHint), problem: problem("activity_days") },
                    &pick("activity_days", &days, &settings.activity_days.to_string())))
                (row(ui, &Row { id: "icon_downloads", label: Text::GeneralIconsSwitch, hint: Some(Text::GeneralIconsHint), problem: None },
                    &switch(ui, "icon_downloads", view.icon_downloads, false)))
            }))
            // Optional extras (#524 task 3). Changing them needs a second step.
            div #extras {
            (group(ui, "extras-group", Text::GeneralGroupExtras, html! {
                @if !view.two_step {
                    p.hint { (ui.t(Text::GeneralExtrasLocked)) }
                }
                @for (name, label, hint, on) in [
                    ("security", Text::FeaturesSecurityLabel, Text::FeaturesSecurityHint, view.features.security),
                    ("metrics", Text::FeaturesMetricsLabel, Text::FeaturesMetricsHint, view.features.metrics),
                    ("git", Text::FeaturesGitLabel, Text::FeaturesGitHint, view.features.git),
                    ("contact", Text::FeaturesContactLabel, Text::FeaturesContactHint, view.features.contact),
                    ("visits", Text::FeaturesVisitsLabel, Text::FeaturesVisitsHint, view.features.visits),
                ] {
                    (row(ui, &Row { id: name, label, hint: Some(hint), problem: None },
                        &switch(ui, name, on, !view.two_step)))
                }
            }))
            }
            // The admin's own look, last: the one group that isn't the site's.
            (group(ui, "look-heading", Text::AccountLookHeading, html! {
                p.hint { (ui.t(Text::GeneralOwnLookNote)) }
                (crate::web::ui::hidden_field("shown", OWN_SHOWN))
                @for choice in own_look::choices(&view.own.look) {
                    (row(ui, &Row { id: choice.id, label: choice.text, hint: Some(choice.hint), problem: None },
                        &switch_of(ui, choice.id, "look", choice.value, choice.on)))
                }
                @if !ui.sets().is_empty() {
                    (row(ui, &Row { id: "colour_set", label: Text::AccountColourSetLegend, hint: Some(Text::AccountColourSetHint), problem: None },
                        &html! { div #colour_set role="radiogroup" aria-label=(ui.t(Text::AccountColourSetLegend)) aria-describedby="colour_set-hint" {
                            (own_look::colour_sets(ui, ui.sets(), view.own.set.as_deref()))
                        } }))
                }
                (row(ui, &Row { id: "rows", label: Text::AccountRowsLabel, hint: Some(Text::AccountRowsHint), problem: None },
                    &own_look::rows_select(ui, view.own.look.rows)))
            }))
            (save_bar(ui, Text::SaveSettingsButton))
        }
    };
    page(ui, Text::SettingsTitle, !problems.is_empty(), main)
}

fn refusal_problem(refused: SettingsRefused) -> Problem {
    match refused {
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
    }
}
