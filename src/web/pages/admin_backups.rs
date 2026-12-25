//! The Backups page (roadmap step 14, f12 and f13): the passphrase, a backup
//! to download now, and scheduled backups.
//!
//! Anyone with admin rights can see the page, but every change and every
//! download needs an admin signed in with two-factor (2026-11-14: a
//! backup holds every password hash and Bottleship's key file).
//!
//! The passphrase and the download are the Admin's alone: a backup opens
//! every secret Bottleship keeps (the Cloudflare token, the mail password,
//! app keys), and those belong to the Admin's own accounts (2026-11-22,
//! #192). Co-Admins may still change the schedule.

use crate::web::confirm::{Confirmed, HighRisk};
use axum::body::{Body, Bytes};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};
use tokio::io::AsyncReadExt;

use crate::auth::{AdminSession, AuthError, Event, Session, TwoStepAdminSession};
use crate::backup::lock::{MIN_PASSPHRASE_CHARS, PassphraseRefused, check_new_passphrase};
use crate::backup::other_disk::{self, Runs};
use crate::backup::words;
use crate::backup::{BackupError, KEEP_DAILY, Kept, LONG_DAYS, Settings};
use crate::web::clock::Moment;
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_BACKUPS, ADMIN_BACKUPS_DOWNLOAD, ADMIN_BACKUPS_PASSPHRASE, ADMIN_BACKUPS_SCHEDULE,
    answer, is_owner, owner_only, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    Choice, InputKind, NoticeKind, Problem, TextField, Ui, choices, notice, page, problem_list,
    submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// How much of a backup is read from disk at a time while it is sent.
const PIECE: usize = 64 * 1024;

/// `GET /admin/backups`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("passphrase_saved") => Some((NoticeKind::Done, Text::BackupPassphraseSavedNotice)),
        Some("schedule_saved") => Some((NoticeKind::Done, Text::BackupsScheduleSavedNotice)),
        Some("no_passphrase") => Some((NoticeKind::Important, Text::BackupsNeedPassphrase)),
        Some("failed") => Some((NoticeKind::Important, Text::BackupFailedNotice)),
        Some("no_space") => Some((NoticeKind::Important, Text::BackupNoSpaceNotice)),
        Some("owner_only") => Some((NoticeKind::Important, Text::OwnerOnlyNotice)),
        _ => None,
    };
    render(&context, message, None, &[]).await
}

/// `POST /admin/backups/passphrase`.
pub async fn save_passphrase(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_BACKUPS);
    }
    let passphrase = answer(&answers, "passphrase");
    let mut problems = Vec::new();
    match check_new_passphrase(passphrase) {
        Ok(()) => {}
        Err(PassphraseRefused::TooShort) => problems.push(Problem {
            field: "passphrase",
            text: Text::BackupPassphraseTooShort {
                min: MIN_PASSPHRASE_CHARS,
            },
        }),
        Err(PassphraseRefused::TooLong) => problems.push(Problem {
            field: "passphrase",
            text: Text::BackupPassphraseTooLong,
        }),
    }
    if passphrase != answer(&answers, "passphrase_again") {
        problems.push(Problem {
            field: "passphrase_again",
            text: Text::BackupPassphrasesDiffer,
        });
    }
    if !problems.is_empty() {
        return render(&context, None, None, &problems).await;
    }
    match context
        .state
        .backups
        .set_passphrase(passphrase.to_string())
        .await
    {
        Ok(()) => {
            log(&context, &who, Event::BackupPassphraseSet, None).await;
            redirect("/admin/backups?notice=passphrase_saved")
        }
        Err(error) => failed(error),
    }
}

/// `POST /admin/backups/schedule`.
pub async fn save_schedule(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let daily = answer(&answers, "schedule") == "daily";
    let website_files = answer(&answers, "website_files") != "no";
    let typed_time = answer(&answers, "time").trim().to_string();
    let Some(at_minute) = read_time(&typed_time) else {
        let problems = [Problem {
            field: "time",
            text: Text::BackupTimeNotATime,
        }];
        let typed = (daily, typed_time, website_files);
        return render(&context, None, Some(typed), &problems).await;
    };
    match context
        .state
        .backups
        .set_schedule(daily, at_minute, website_files)
        .await
    {
        Ok(()) => {
            // Stored as the time, or the word "off", like other settings.
            let when = if daily {
                shown_time(at_minute)
            } else {
                "off".to_string()
            };
            log(
                &context,
                &who,
                Event::BackupScheduleChanged,
                Some(when.clone()),
            )
            .await;
            // Off also stops the "backups are stale" alert (#212).
            crate::web::pages::common::tell_admin_after(
                &context,
                who.account_id(),
                move |co_admin| crate::auth::co_admin::said::backup_schedule(co_admin, &when),
            )
            .await;
            redirect("/admin/backups?notice=schedule_saved#schedule-heading")
        }
        Err(error) => failed(error),
    }
}

/// `POST /admin/backups/download`: makes a backup and sends it.
pub async fn download(who: TwoStepAdminSession, HighRisk(posted): HighRisk) -> Response {
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_BACKUPS);
    }
    let website_files = answer(&answers, "website_files") != "no";
    let made = context
        .state
        .backups
        .make_for_download(website_files, now())
        .await;
    let download = match made {
        Ok(download) => download,
        Err(BackupError::NoPassphrase) => return redirect("/admin/backups?notice=no_passphrase"),
        Err(BackupError::NoSpace { .. }) => return redirect("/admin/backups?notice=no_space"),
        Err(error) => {
            crate::backup::log_failure(&error);
            return redirect("/admin/backups?notice=failed");
        }
    };
    log(&context, &who, Event::BackupDownloaded, None).await;
    // Opened before its folder is deleted (when `download` is dropped at the
    // end of this function): the open file stays readable until sent.
    let file = match tokio::fs::File::open(&download.path).await {
        Ok(file) => file,
        Err(error) => return server_error(AuthError::Files(error)),
    };
    let pieces = futures_util::stream::unfold(file, |mut file| async move {
        let mut piece = vec![0u8; PIECE];
        match file.read(&mut piece).await {
            Ok(0) => None,
            Ok(got) => {
                piece.truncate(got);
                Some((Ok::<_, std::io::Error>(Bytes::from(piece)), file))
            }
            Err(error) => Some((Err(error), file)),
        }
    });
    (
        [
            (CONTENT_TYPE, "application/octet-stream".to_string()),
            (CONTENT_LENGTH, download.size.to_string()),
            (CONTENT_DISPOSITION, download.content_disposition()),
            (CACHE_CONTROL, "no-store".to_string()),
        ],
        Body::from_stream(pieces),
    )
        .into_response()
}

/// `03:00` or `3:00` → minutes after midnight.
fn read_time(text: &str) -> Option<i64> {
    let (hours, minutes) = text.split_once(':')?;
    let number = |part: &str, most: i64| -> Option<i64> {
        let part = part.trim();
        let valid = (1..=2).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
        valid
            .then(|| part.parse().ok())
            .flatten()
            .filter(|n| *n <= most)
    };
    Some(number(hours, 23)? * 60 + number(minutes, 59)?)
}

fn shown_time(at_minute: i64) -> String {
    format!("{:02}:{:02}", at_minute / 60, at_minute % 60)
}

/// A failure the admin can't fix from the form.
fn failed(error: BackupError) -> Response {
    match error {
        BackupError::Db(error) => server_error(AuthError::Db(error)),
        other => {
            crate::backup::log_failure(&other);
            redirect("/admin/backups?notice=failed")
        }
    }
}

/// The page. `typed`: the schedule form as it was sent, when it has a
/// problem (on, time, website files).
async fn render(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    typed: Option<(bool, String, bool)>,
    problems: &[Problem],
) -> Response {
    let backups = &context.state.backups;
    let settings = match backups.settings().await {
        Ok(settings) => settings,
        Err(error) => return failed(error),
    };
    let kept = match backups.kept() {
        Ok(kept) => kept,
        Err(error) => return server_error(AuthError::Files(error)),
    };
    let zone = match context.state.auth.site_settings().await {
        Ok(site) => crate::auth::time_zone(&site.time_zone).unwrap_or(jiff::tz::TimeZone::UTC),
        Err(error) => return server_error(error),
    };
    let can_change = matches!(context.session, Some(Session::TwoStepAdmin(_)));
    let owner = match &context.session {
        Some(session) => is_owner(context, session.account_id()).await,
        None => false,
    };
    let ui = Ui::current();
    let view = View {
        settings: &settings,
        kept: &kept,
        zone: &zone,
        folder: &backups.folder().display().to_string(),
        same_disk: backups.same_disk(),
        wanted: context
            .query
            .get("folder")
            .map(|folder| folder.trim().to_string()),
        typed,
    };
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::BackupsTitle), crate::web::ui::PageHead::lead(ui.t(Text::BackupsIntro)).more(ui.t(Text::BackupsIntroMore))))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if !can_change {
            (crate::web::ui::two_factor_gate(&ui, Text::BackupsNeedTwoStep))
        }
        (crate::web::ui::gated(&ui, can_change, html! {
            (passphrase_section(&ui, &settings, problems, owner))
            (download_section(&ui, &settings, owner))
            (schedule_section(&ui, &view, problems))
        }))
    };
    page(&ui, Text::BackupsTitle, !problems.is_empty(), main)
}

struct View<'a> {
    settings: &'a Settings,
    kept: &'a [Kept],
    zone: &'a jiff::tz::TimeZone,
    folder: &'a str,
    same_disk: bool,
    /// The folder typed for the lines of [`other_disk`]; never saved.
    wanted: Option<String>,
    typed: Option<(bool, String, bool)>,
}

fn passphrase_section(ui: &Ui, settings: &Settings, problems: &[Problem], owner: bool) -> Markup {
    crate::web::ui::section(
        ui,
        "passphrase-heading",
        Text::BackupPassphraseHeading,
        Some(html! { (ui.t(Text::BackupPassphraseIntro)) }),
        html! {
            (notice(ui, NoticeKind::Important, Text::BackupPassphraseWarning))
            @if settings.has_passphrase {
                p { (ui.t(Text::BackupPassphraseIsSet)) }
                p { (ui.t(Text::BackupPassphraseChangeNote)) }
            } @else {
                p { (ui.t(Text::BackupPassphraseNotSet)) }
            }
            @if !owner {
                p.hint { (ui.t(Text::OwnerOnlyHint)) }
            } @else {
                form method="post" action=(ADMIN_BACKUPS_PASSPHRASE) novalidate {
                    (text_field(ui, &TextField {
                        name: "passphrase",
                        label: Text::BackupPassphraseLabel,
                        hint: Some(Text::BackupPassphraseHint { min: MIN_PASSPHRASE_CHARS }),
                        value: "",
                        problem: problem_for(problems, "passphrase"),
                        autocomplete: "new-password",
                        input: InputKind::secret(settings.has_passphrase),
                    }))
                    (text_field(ui, &TextField {
                        name: "passphrase_again",
                        label: Text::BackupPassphraseAgainLabel,
                        hint: None,
                        value: "",
                        problem: problem_for(problems, "passphrase_again"),
                        autocomplete: "new-password",
                        input: InputKind::Password,
                    }))
                    (submit_button(ui, Text::SaveBackupPassphraseButton))
                }
            }
        },
    )
}

fn website_files_choice(ui: &Ui, included: bool) -> Markup {
    choices(
        ui,
        "website_files",
        Text::BackupWebsiteFilesLegend,
        &[
            Choice {
                value: "yes",
                label: Text::BackupWebsiteFilesYes,
            },
            Choice {
                value: "no",
                label: Text::BackupWebsiteFilesNo,
            },
        ],
        if included { "yes" } else { "no" },
    )
}

fn download_section(ui: &Ui, settings: &Settings, owner: bool) -> Markup {
    crate::web::ui::section(
        ui,
        "download-heading",
        Text::DownloadBackupHeading,
        None,
        html! {
            @if !owner {
                p.hint { (ui.t(Text::OwnerOnlyHint)) }
            } @else if settings.has_passphrase {
                p { (ui.t(Text::DownloadBackupIntro)) }
                form method="post" action=(ADMIN_BACKUPS_DOWNLOAD) {
                    (website_files_choice(ui, true))
                    (submit_button(ui, Text::DownloadBackupButton))
                }
            } @else {
                p { (ui.t(Text::BackupsNeedPassphrase)) }
            }
        },
    )
}

fn schedule_section(ui: &Ui, view: &View<'_>, problems: &[Problem]) -> Markup {
    let settings = view.settings;
    let (daily, time, website_files) = view.typed.clone().unwrap_or_else(|| {
        (
            settings.daily,
            shown_time(settings.at_minute),
            settings.website_files,
        )
    });
    html! {
        (crate::web::ui::section(ui, "schedule-heading", Text::BackupsScheduleHeading, Some(html! { (ui.t(Text::BackupsScheduleIntro { keep: KEEP_DAILY, long_days: LONG_DAYS })) }), html! {
            // A path in monospace, on its own line (#234).
            p { (ui.t(Text::BackupsFolderLabel)) (' ') code { (view.folder) } }
            @if view.same_disk {
                (notice(ui, NoticeKind::Important, Text::BackupsSameDiskWarning))
            }
            @if !settings.has_passphrase {
                p { (ui.t(Text::BackupsNeedPassphrase)) }
            }
            @match (&settings.last_tried_at, &settings.last_problem) {
                (None, _) => p { (ui.t(Text::BackupsNoneYet)) },
                (Some(_), None) => (notice(ui, NoticeKind::Done, Text::BackupsLastWorked)),
                (Some(_), Some(problem)) => {
                    (notice(ui, NoticeKind::Important, Text::BackupsLastFailed))
                    p { (problem) }
                }
            }
            // The setting itself is the control: no Change link (#524).
            form method="post" action=(ADMIN_BACKUPS_SCHEDULE) novalidate {
                (choices(ui, "schedule", Text::BackupsScheduleLegend, &[
                    Choice { value: "off", label: Text::BackupsScheduleOff },
                    Choice { value: "daily", label: Text::BackupsScheduleDaily },
                ], if daily { "daily" } else { "off" }))
                (text_field(ui, &TextField {
                    name: "time",
                    label: Text::BackupTimeLabel,
                    hint: Some(Text::BackupTimeHint),
                    value: &time,
                    problem: problem_for(problems, "time"),
                    autocomplete: "off",
                    input: InputKind::Code,
                }))
                (website_files_choice(ui, website_files))
                (submit_button(ui, Text::SaveBackupScheduleButton))
            }
        }))
        @if view.same_disk { (other_disk(other_disk::here(), view.wanted.as_deref())) }
        (crate::web::ui::section(ui, "kept-heading", Text::BackupsKeptHeading, None, html! {
            @if view.kept.is_empty() {
                (crate::web::ui::empty_state(ui, Text::BackupsNoneKept, Text::BackupsNoneKeptHow, None))
            } @else {
                (table_box("kept-heading", html! {
                    table {
                        thead { tr {
                            th scope="col" { (ui.t(Text::BackupsMadeColumn)) }
                            th scope="col" { (ui.t(Text::ColumnSize)) }
                            th scope="col" { (ui.t(Text::BackupsKindColumn)) }
                        } }
                        tbody {
                            @for backup in view.kept {
                                @let made = Moment::in_zone(backup.made_at, view.zone);
                                tr {
                                    td { time datetime=(made.machine) { (made.shown) } }
                                    td { (ui.t(Text::FileSize { bytes: i64::try_from(backup.size).unwrap_or(i64::MAX) })) }
                                    td {
                                        @if backup.long {
                                            (ui.t(Text::BackupsKindLong { days: LONG_DAYS }))
                                        } @else {
                                            (ui.t(Text::BackupsKindDaily))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }))
            }
        }))
    }
}

/// The finished lines that put the backups on another disk (#634).
fn other_disk((runs, selinux): (Runs, bool), wanted: Option<&str>) -> Markup {
    let usable = wanted.filter(|folder| other_disk::usable(folder));
    let wrong = wanted.is_some() && usable.is_none();
    let folder = usable.unwrap_or(words::EXAMPLE_FOLDER);
    let one = |runs: Runs| {
        let steps = other_disk::steps(runs, selinux, folder);
        let copied = |part: &str, text: &str| {
            let id = format!("disk-{part}-{}", steps.file.map_or("docker", |_| "podman"));
            html! {
                pre.snippet id=(id) { code { (text) } }
                p {
                    button.button.button-secondary type="button" data-copy=(id) data-copied=(words::COPIED) hidden { (words::COPY) }
                }
            }
        };
        html! {
            p { (words::MAKE) }
            (copied("make", &steps.make))
            @if let Some(file) = steps.file {
                p { (words::PODMAN_ADD) (' ') code { (file) } }
            } @else {
                p { (words::DOCKER_ADD) }
            }
            (copied("lines", &steps.lines))
            p.hint {
                @if steps.file.is_none() { (words::DOCKER_MERGE) (' ') }
                (words::ALREADY)
            }
            p { @if steps.file.is_some() { (words::RESTART) } @else { (words::DOCKER_RESTART) } }
            (copied("restart", steps.restart))
        }
    };
    html! {
        section.card.part aria-labelledby="other-disk" {
            h2 #other-disk { (words::HEADING) }
            p { @if runs == Runs::Unknown { (words::INTRO_UNKNOWN) } @else { (words::INTRO) } }
            form method="get" action={ (ADMIN_BACKUPS) "#other-disk" } {
                div.field.field-has-problem[wrong] {
                    label.label for="other-folder" { (words::FOLDER_LABEL) }
                    p.hint #other-folder-hint { (words::FOLDER_HINT) }
                    @if wrong { p.field-problem #other-folder-problem { (words::FOLDER_WRONG) } }
                    input.text-input #other-folder type="text" name="folder" value=(wanted.unwrap_or(folder)) maxlength="200"
                        autocomplete="off" spellcheck="false" aria-invalid=[wrong.then_some("true")] aria-describedby="other-folder-hint";
                }
                button.button.button-secondary type="submit" { (words::FOLDER_BUTTON) }
            }
            @if !wrong {
                @if runs == Runs::Unknown {
                    h3 { (words::WITH_PODMAN) }
                    (one(Runs::OwnPodman))
                    h3 { (words::WITH_DOCKER) }
                    (one(Runs::Docker))
                } @else {
                    (one(runs))
                }
                p.hint { (words::AFTER) }
            }
        }
    }
}

/// Writes the change to the activity log. The change itself is already
/// made, so a log that can't be written is reported on the server, not to
/// the admin as a failed change.
async fn log(context: &Context, who: &TwoStepAdminSession, event: Event, after: Option<String>) {
    if let Err(error) = context
        .state
        .auth
        .log_admin_change(&who.as_admin(), event, after, context.from, now())
        .await
    {
        crate::backup::log_not_logged(&error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_for_another_disk_fit_how_it_runs() {
        let podman = other_disk((Runs::OwnPodman, false), Some("/mnt/disk2/b")).into_string();
        let folder = "/mnt/disk2/b";
        assert!(
            podman.contains(&format!("{folder}:{}", words::INSIDE)),
            "{podman}"
        );
        assert!(!podman.contains("compose"), "{podman}");
        let wrong = other_disk((Runs::Docker, false), Some("/mnt/a\"; reboot")).into_string();
        assert!(
            wrong.contains(words::FOLDER_WRONG) && !wrong.contains("snippet"),
            "{wrong}"
        );
        let unknown = other_disk((Runs::Unknown, false), None).into_string();
        assert!(unknown.contains(words::WITH_PODMAN) && unknown.contains(words::WITH_DOCKER));
    }

    #[test]
    fn times_are_read_as_hours_and_minutes() {
        assert_eq!(read_time("03:00"), Some(180));
        assert_eq!(read_time("3:05"), Some(185));
        assert_eq!(read_time("23:59"), Some(23 * 60 + 59));
        for bad in [
            "24:00", "12:60", "3", "", "3:5:0", "-1:00", "aa:bb", "003:00",
        ] {
            assert_eq!(read_time(bad), None, "{bad}");
        }
        assert_eq!(shown_time(185), "03:05");
    }
}
