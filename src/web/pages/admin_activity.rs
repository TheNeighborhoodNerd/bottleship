//! The activity log, as the admin reads it (roadmap step 6, f11).
//!
//! Newest first, a page at a time. The log itself is written by the back end
//! inside the same change it describes (see `auth::activity`).

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{ActivityEntry, AdminSession, Event};

use crate::web::clock::Moment;
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_ACTIVITY, ADMIN_UNBLOCK, answer, button_with_value, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, labelled_value, notice, page};
use crate::web::{Context, Posted, now};

/// Entries shown per page.
const PAGE_SIZE: usize = 100;

/// `GET /admin/activity`, or `?older_than=123` for the next page.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let auth = &context.state.auth;
    let older_than = context
        .query
        .get("older_than")
        .and_then(|id| id.parse::<i64>().ok());
    // `?show=second_step`: only failed second-step events (#498).
    let only_second_step = context.query.get("show") == Some("second_step");
    let read = if only_second_step {
        auth.activity_failed_second_step(&who, older_than, PAGE_SIZE)
            .await
    } else {
        auth.activity(&who, older_than, PAGE_SIZE).await
    };
    let (entries, settings, blocked) = match (
        read,
        auth.site_settings().await,
        auth.blocked_addresses(&who, now()).await,
    ) {
        (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => {
            return server_error(error);
        }
        (Ok(entries), Ok(settings), Ok(blocked)) => (entries, settings, blocked),
    };
    let message = (context.query.get("notice") == Some("unblocked"))
        .then_some((NoticeKind::Done, Text::UnblockedNotice));
    let ui = Ui::current();
    // A full page may have more after it.
    let next = (entries.len() == PAGE_SIZE)
        .then(|| entries.last().map(|entry| entry.id))
        .flatten();

    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::ActivityTitle), crate::web::ui::PageHead::default().id("activity-heading")))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }

        (crate::web::ui::section(&ui, "activity-log", Text::ActivityTitle, Some(html! { (ui.t(Text::ActivityIntro { days: settings.activity_days })) }), html! {
            p #activity-filter {
                @if only_second_step {
                    (ui.t(Text::ActivityFilterOn)) (' ')
                    a href="/admin/activity" { (ui.t(Text::ActivityFilterShowAll)) }
                } @else {
                    a href="/admin/activity?show=second_step" { (ui.t(Text::ActivityFilterSecondStep)) }
                }
            }
            @if entries.is_empty() {
                p { (ui.t(Text::ActivityEmpty)) }
            } @else {
                (table_box("activity-heading", html! {
                    table.stack {
                        thead {
                            tr {
                                th scope="col" { (ui.t(Text::ColumnWhen)) }
                                th scope="col" { (ui.t(Text::ColumnWho)) }
                                th scope="col" { (ui.t(Text::ColumnWhat)) }
                                th scope="col" { (ui.t(Text::ColumnDetails)) }
                                th scope="col" { (ui.t(Text::ColumnFrom)) }
                            }
                        }
                        tbody {
                            @for entry in &entries {
                                (entry_row(&ui, entry))
                            }
                        }
                    }
                }))
            }
            @if let Some(next) = next {
                p { a href=(format!("/admin/activity?{}older_than={next}", if only_second_step { "show=second_step&" } else { "" })) { (ui.t(Text::OlderEntriesLink)) } }
            }
        }))

        (crate::web::ui::section(&ui, "blocked-heading", Text::BlockedHeading, Some(html! { (ui.t(Text::BlockedIntro)) }), html! {
            @if blocked.is_empty() {
                p { (ui.t(Text::NoneBlocked)) }
            } @else {
                (table_box("blocked-heading", html! {
                    table {
                        thead {
                            tr {
                                th scope="col" { (ui.t(Text::ColumnAddress)) }
                                th scope="col" { (ui.t(Text::ColumnBlockedFor)) }
                                th scope="col" { span.visually-hidden { (ui.t(Text::UnblockButton)) } }
                            }
                        }
                        tbody {
                            @for block in &blocked {
                                tr {
                                    th scope="row" { (block.address) }
                                    td { (ui.t(Text::MinutesShort { minutes: (block.wait_seconds + 59) / 60 })) }
                                    td {
                                        (button_with_value(&ui, ADMIN_UNBLOCK, "address", &block.address, Text::UnblockButton, Some((Text::UnblockContext, &block.address))))
                                    }
                                }
                            }
                        }
                    }
                }))
            }
        }))
    };
    page(&ui, Text::ActivityTitle, false, main)
}

pub(crate) fn event_text(event: Option<Event>) -> Text {
    match event {
        Some(Event::SignedIn) => Text::EventSignedIn,
        Some(Event::SignInFailed) => Text::EventSignInFailed,
        Some(Event::SignInFailedUnknownName) => Text::EventSignInFailedUnknownName,
        Some(Event::WrongCode) => Text::EventWrongCode,
        Some(Event::CodeLimitReached) => Text::EventCodeLimitReached,
        Some(Event::SignedOut) => Text::EventSignedOut,
        Some(Event::SignedOutOtherBrowser) => Text::EventSignedOutOtherBrowser,
        Some(Event::SignedOutEverywhere) => Text::EventSignedOutEverywhere,
        Some(Event::TwoFactorOn) => Text::EventTwoFactorOn,
        Some(Event::TwoFactorOff) => Text::EventTwoFactorOff,
        Some(Event::PasskeyAdded) => Text::EventPasskeyAdded,
        Some(Event::PasskeyRemoved) => Text::EventPasskeyRemoved,
        Some(Event::PasskeyRefused) => Text::EventPasskeyRefused,
        Some(Event::PasskeyNeeded) => Text::EventPasskeyNeeded,
        Some(Event::TwoFactorReset) => Text::EventTwoFactorReset,
        Some(Event::PasswordChanged) => Text::EventPasswordChanged,
        Some(Event::AccountCreated) => Text::EventAccountCreated,
        Some(Event::GroupCreated) => Text::EventGroupCreated,
        Some(Event::GroupDeleted) => Text::EventGroupDeleted,
        Some(Event::GroupsChanged) => Text::EventGroupsChanged,
        Some(Event::SettingChanged) => Text::EventSettingChanged,
        Some(Event::SiteAdded) => Text::EventSiteAdded,
        Some(Event::SiteUploaded) => Text::EventSiteUploaded,
        Some(Event::SiteVersionChanged) => Text::EventSiteVersionChanged,
        Some(Event::HomeUploaded) => Text::EventHomeUploaded,
        Some(Event::HomeVersionChanged) => Text::EventHomeVersionChanged,
        Some(Event::PageHtmlUploaded) => Text::EventPageHtmlUploaded,
        Some(Event::PageHtmlVersionChanged) => Text::EventPageHtmlVersionChanged,
        Some(Event::OutsideAllowed) => Text::EventOutsideAllowed,
        Some(Event::OutsideStopped) => Text::EventOutsideStopped,
        Some(Event::SiteDeleted) => Text::EventSiteDeleted,
        Some(Event::SiteAccessChanged) => Text::EventSiteAccessChanged,
        Some(Event::SiteMenuChanged) => Text::EventSiteMenuChanged,
        Some(Event::AccountDeleted) => Text::EventAccountDeleted,
        Some(Event::RoleChanged) => Text::EventRoleChanged,
        Some(Event::AddressUnblocked) => Text::EventAddressUnblocked,
        Some(Event::DashboardAdded) => Text::EventDashboardAdded,
        Some(Event::DashboardChanged) => Text::EventDashboardChanged,
        Some(Event::SearchEnginesChanged) => Text::EventSearchEnginesChanged,
        Some(Event::DashboardDeleted) => Text::EventDashboardDeleted,
        Some(Event::PageAdded) => Text::EventPageAdded,
        Some(Event::PageChanged) => Text::EventPageChanged,
        Some(Event::PageDeleted) => Text::EventPageDeleted,
        Some(Event::CaddySent) => Text::EventCaddySent,
        Some(Event::CaddyWritten) => Text::EventCaddyWritten,
        Some(Event::CaddyFileLeft) => Text::EventCaddyFileLeft,
        Some(Event::WentOnline) => Text::EventWentOnline,
        Some(Event::WentHomeNetworkOnly) => Text::EventWentHomeNetworkOnly,
        Some(Event::AppAdded) => Text::EventAppAdded,
        Some(Event::AppChanged) => Text::EventAppChanged,
        Some(Event::PasswordReset) => Text::EventPasswordReset,
        Some(Event::InviteMade) => Text::EventInviteMade,
        Some(Event::InviteUsed) => Text::EventInviteUsed,
        Some(Event::InviteCancelled) => Text::EventInviteCancelled,
        Some(Event::InviteEmailed) => Text::EventInviteEmailed,
        Some(Event::BackupPassphraseSet) => Text::EventBackupPassphraseSet,
        Some(Event::BackupScheduleChanged) => Text::EventBackupScheduleChanged,
        Some(Event::BackupDownloaded) => Text::EventBackupDownloaded,
        Some(Event::BackupRestored) => Text::EventBackupRestored,
        Some(Event::MailSettingsChanged) => Text::EventMailSettingsChanged,
        Some(Event::MailTestSent) => Text::EventMailTestSent,
        Some(Event::MailForgotten) => Text::EventMailForgotten,
        Some(Event::EmailSet) => Text::EventEmailSet,
        Some(Event::EmailConfirmed) => Text::EventEmailConfirmed,
        Some(Event::EmailRemoved) => Text::EventEmailRemoved,
        Some(Event::PasswordResetAsked) => Text::EventPasswordResetAsked,
        Some(Event::PasswordResetByEmail) => Text::EventPasswordResetByEmail,
        Some(Event::AdminAlertRaised) => Text::EventAdminAlertRaised,
        Some(Event::AdminAlertDismissed) => Text::EventAdminAlertDismissed,
        Some(Event::JellyfinImported) => Text::EventJellyfinImported,
        Some(Event::JellyfinSettingsChanged) => Text::EventJellyfinSettingsChanged,
        Some(Event::JellyfinForgotten) => Text::EventJellyfinForgotten,
        Some(Event::AppDeleted) => Text::EventAppDeleted,
        Some(Event::AppAsked) => Text::EventAppAsked,
        Some(Event::PlexImported) => Text::EventPlexImported,
        Some(Event::PlexSettingsChanged) => Text::EventPlexSettingsChanged,
        Some(Event::PlexForgotten) => Text::EventPlexForgotten,
        Some(Event::LoginAdded) => Text::EventLoginAdded,
        Some(Event::LoginRemoved) => Text::EventLoginRemoved,
        Some(Event::PasswordSet) => Text::EventPasswordSet,
        Some(Event::ProviderAdded) => Text::EventProviderAdded,
        Some(Event::ProviderRemoved) => Text::EventProviderRemoved,
        Some(Event::LogoChanged) => Text::EventLogoChanged,
        Some(Event::RedirectAdded) => Text::EventRedirectAdded,
        Some(Event::RedirectRemoved) => Text::EventRedirectRemoved,
        Some(Event::DownloadedOwnData) => Text::EventDownloadedOwnData,
        Some(Event::DeletedOwnAccount) => Text::EventDeletedOwnAccount,
        Some(Event::AnnouncementMade) => Text::EventAnnouncementMade,
        Some(Event::AnnouncementEnded) => Text::EventAnnouncementEnded,
        Some(Event::AnnouncementDeleted) => Text::EventAnnouncementDeleted,
        Some(Event::MaintenanceOn) => Text::EventMaintenanceOn,
        Some(Event::MaintenanceOff) => Text::EventMaintenanceOff,
        Some(Event::UpdateSettingsChanged) => Text::EventUpdateSettingsChanged,
        Some(Event::PluginInstalled) => Text::EventPluginInstalled,
        Some(Event::PluginSwitchedOn) => Text::EventPluginSwitchedOn,
        Some(Event::PluginSwitchedOff) => Text::EventPluginSwitchedOff,
        Some(Event::PluginRemoved) => Text::EventPluginRemoved,
        Some(Event::CollectionAdded) => Text::EventCollectionAdded,
        Some(Event::CollectionChanged) => Text::EventCollectionChanged,
        Some(Event::CollectionDeleted) => Text::EventCollectionDeleted,
        Some(Event::CollectionRowChanged) => Text::EventCollectionRowChanged,
        Some(Event::SignInRefusedAccessEnded) => Text::EventSignInRefusedAccessEnded,
        Some(Event::AccessEnded) => Text::EventAccessEnded,
        Some(Event::AccountLocked) => Text::EventAccountLocked,
        Some(Event::AccountUnlocked) => Text::EventAccountUnlocked,
        Some(Event::AccessChanged) => Text::EventAccessChanged,
        None => Text::EventUnknown,
    }
}

/// What a setting's stored name is called on screen. An unknown name (from a
/// newer Bottleship) is shown as stored.
fn subject_shown(ui: &Ui, entry: &ActivityEntry) -> Option<String> {
    let subject = entry.subject.as_deref()?;
    if entry.event == Some(Event::SettingChanged) {
        return Some(
            match subject {
                "site_name" => ui.t(Text::SettingSiteName),
                "activity_days" => ui.t(Text::SettingActivityDays),
                "time_zone" => ui.t(Text::SettingTimeZone),
                "theme" => ui.t(Text::SettingTheme),
                "custom_css" => ui.t(Text::SettingCustomCss),
                other => other.to_string().into(),
            }
            .into_owned(),
        );
    }
    Some(subject.to_string())
}

fn entry_row(ui: &Ui, entry: &ActivityEntry) -> Markup {
    let when = Moment::in_zone(entry.at, &ui.time_zone);
    let empty = |value: &Option<String>| match value.as_deref() {
        None | Some("") => ui.t(Text::NoneShort).into_owned(),
        Some(value) => value.to_string(),
    };
    html! {
        tr {
            td data-label=(ui.t(Text::ColumnWhen)) { time datetime=(when.machine) { (when.shown) } }
            td data-label=(ui.t(Text::ColumnWho)) {
                @match &entry.actor_name {
                    Some(name) => (name),
                    None => (ui.t(Text::NobodyNamed)),
                }
            }
            td data-label=(ui.t(Text::ColumnWhat)) { (ui.t(event_text(entry.event))) }
            td.cell-wrap data-label=(ui.t(Text::ColumnDetails)) {
                @if let Some(subject) = subject_shown(ui, entry) {
                    span.change { (subject) }
                }
                @if entry.before.is_some() || entry.after.is_some() {
                    (labelled_value(ui, Text::ChangeBefore, &empty(&entry.before)))
                    (labelled_value(ui, Text::ChangeAfter, &empty(&entry.after)))
                }
            }
            td data-label=(ui.t(Text::ColumnFrom)) { (entry.address.as_deref().unwrap_or("")) }
        }
    }
}

/// `POST /admin/activity/unblock`: lets a blocked address sign in again now.
pub async fn unblock(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(address) = crate::auth::read_counted_address(answer(&answers, "address")) else {
        return redirect(ADMIN_ACTIVITY);
    };
    match context
        .state
        .auth
        .unblock_address(&who, address, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => redirect("/admin/activity?notice=unblocked"),
    }
}
