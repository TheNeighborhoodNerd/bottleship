//! Settings → Tokens: tokens for build jobs (step 34, `f18`: each uploads new
//! versions of one website) and for programs (step 35, `f112`: each holds
//! chosen capabilities, the same ones plugins ask for, and may be sent
//! events). Shown once; stored only as a hash.

use crate::web::confirm::HighRisk;
use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::capabilities::{Capability, Grant, Holder};
use crate::events::EventKind;
use crate::tokens::{self, Power};
use crate::web::clock::Moment;
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_TOKENS, ADMIN_TOKENS_REVOKE, answer, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    Checkbox, InputKind, NoticeKind, Problem, TextField, Ui, grouped_checkboxes, hidden_field,
    notice, page, problem_list, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// What an admin types on a "make a token" form.
#[derive(Default)]
struct Typed {
    kind: String,
    name: String,
    site: String,
    days: String,
    grants: Vec<String>,
    events_url: String,
}

/// What a program token may be given, with the words shown for each: the
/// capabilities that have something behind them (a token never gets a
/// power before it is built).
struct Choices {
    /// Each box's group heading, value and words, in the order shown.
    boxes: Vec<(String, String, String)>,
}

async fn choices(context: &Context, ui: &Ui) -> Result<Choices, crate::auth::AuthError> {
    let collections = context.state.collections().list().await?;
    let connections = context.state.connections().list().await?;
    let mut boxes = Vec::new();
    let mut add = |group: Text, grant: Grant, shown: &str| {
        let (text, _) = super::admin_plugins::capability_words(&grant);
        boxes.push((
            ui.t(group).into_owned(),
            tokens::grant_value(&grant),
            tokens::uploader_label(&ui.t(text), shown),
        ));
    };
    for collection in &collections {
        add(
            Text::TokenGroupTables,
            Grant::new(Capability::ReadCollection, &collection.slug),
            &collection.name,
        );
        add(
            Text::TokenGroupTables,
            Grant::new(Capability::WriteCollection, &collection.slug),
            &collection.name,
        );
    }
    for connection in &connections {
        add(
            Text::TokenGroupConnections,
            Grant::new(Capability::AskApp, &connection.id.to_string()),
            &connection.name,
        );
    }
    // Grouped as on Notifications. Intrusion alerts are never offered: no
    // plugin or token reads security alerts (step 50).
    // Each event is just its words; "Be told about" is said once, in the
    // group's heading (#201: every box repeated it).
    for group in crate::events::EventGroup::ALL {
        let heading = ui.t_with(Text::TokenHearGroup, &ui.t(group_words(group)));
        for kind in EventKind::ALL
            .into_iter()
            // "Still not answering" goes to whoever hears "not answering".
            .filter(|kind| {
                kind.group() == group && !kind.is_admins_only() && *kind != EventKind::AppStillDown
            })
        {
            boxes.push((
                heading.clone(),
                tokens::grant_value(&Grant::new(Capability::HearEvents, kind.key())),
                ui.t(kind_words(kind)).into_owned(),
            ));
        }
    }
    Ok(Choices { boxes })
}

/// Words for a group of event kinds.
pub fn group_words(group: crate::events::EventGroup) -> Text {
    use crate::events::EventGroup;
    match group {
        EventGroup::Bottleship => Text::EventGroupBottleship,
        EventGroup::Accounts => Text::EventGroupAccounts,
        EventGroup::Apps => Text::EventGroupApps,
        EventGroup::Backups => Text::EventGroupBackups,
        EventGroup::Address => Text::EventGroupAddress,
        EventGroup::Machines => Text::EventGroupMachines,
        EventGroup::Network => Text::EventGroupNetwork,
        EventGroup::Intrusions => Text::EventGroupIntrusions,
    }
}

/// Words for an event kind.
pub fn kind_words(kind: EventKind) -> Text {
    match kind {
        EventKind::MemberJoined => Text::EventMemberJoined,
        EventKind::MemberLeft => Text::EventMemberLeft,
        EventKind::MemberExpired => Text::EventMemberExpired,
        EventKind::AppDown => Text::EventAppDown,
        EventKind::AppUp => Text::EventAppUp,
        EventKind::AppStillDown => Text::EventAppStillDown,
        EventKind::BackupFinished => Text::EventBackupFinished,
        EventKind::BackupFailed => Text::EventBackupFailed,
        EventKind::EdgeWarning => Text::EventEdgeWarning,
        EventKind::CertExpiring => Text::EventCertExpiring,
        EventKind::DomainExpiring => Text::EventDomainExpiring,
        EventKind::AdminSignIn => Text::EventAdminSignIn,
        EventKind::CoAdminAction => Text::EventCoAdminAction,
        EventKind::UpdatePutBack => Text::EventUpdatePutBack,
        EventKind::UpdateBroken => Text::EventUpdateBroken,
        EventKind::MachineWarning => Text::EventMachineWarning,
        EventKind::MachineCleared => Text::EventMachineCleared,
        EventKind::BottleshipDown => Text::EventBottleshipDown,
        EventKind::CloudflareProblem => Text::EventCloudflareProblem,
        EventKind::CloudflareAddress => Text::EventCloudflareAddress,
        EventKind::DeviceNew => Text::EventDeviceNew,
        EventKind::DeviceChanged => Text::EventDeviceChanged,
        EventKind::DevicePortNew => Text::EventDevicePortNew,
        EventKind::DeviceGone => Text::EventDeviceGone,
        EventKind::DeviceCertificate => Text::EventDeviceCertificate,
        EventKind::DeviceExposed => Text::EventDeviceExposed,
        EventKind::NumberAlert => Text::EventNumberAlert,
        EventKind::ContainerAlert => Text::EventContainerAlert,
        EventKind::StackPutBack => Text::EventStackPutBack,
        EventKind::StackWaiting => Text::EventStackWaiting,
        EventKind::ContainerJobFailed => Text::EventContainerJobFailed,
        EventKind::NumberCleared => Text::EventNumberCleared,
        EventKind::HeartbeatLate => Text::EventHeartbeatLate,
        EventKind::HeartbeatBack => Text::EventHeartbeatBack,
        EventKind::HeartbeatFailed => Text::EventHeartbeatFailed,
        EventKind::HeartbeatStuck => Text::EventHeartbeatStuck,
        EventKind::IntrusionAlert => Text::EventIntrusionAlert,
        EventKind::SuricataStopped => Text::EventSuricataStopped,
        EventKind::SuricataBack => Text::EventSuricataBack,
        EventKind::ReportNew => Text::EventReportNew,
        EventKind::CameraZone => Text::EventCameraZone,
        EventKind::AppOpened => Text::EventAppOpened,
        EventKind::SecurityUpdates => Text::EventSecurityUpdates,
        EventKind::HostRestarted => Text::EventHostRestarted,
        EventKind::NewBottleship => Text::EventNewBottleship,
        EventKind::LinkSlowed => Text::EventLinkSlowed,
        EventKind::DiskFullSoon => Text::EventDiskFullSoon,
        EventKind::AppUpdates => Text::EventAppUpdates,
        EventKind::AppSlow => Text::EventAppSlow,
        EventKind::InternetOut => Text::EventInternetOut,
        EventKind::DeviceOffline => Text::EventDeviceOffline,
        EventKind::MediaRequest => Text::EventMediaRequest,
        EventKind::WeeklySummary => Text::EventWeeklySummary,
        EventKind::FailedSignIns => Text::EventFailedSignIns,
        EventKind::BackupStale => Text::EventBackupStale,
    }
}

fn made_notice(ui: &Ui, name: &str, token: &str, events_secret: Option<&str>) -> Markup {
    html! {
        div.notice.notice-important role="status" {
            h2 { (ui.t(Text::TokenMadeHeading)) (' ') (name) }
            p { (ui.t(Text::TokenShownOnce)) }
            p { code.key { (token) } }
            @if let Some(secret) = events_secret {
                p { (ui.t(Text::TokenEventsSecretWord)) }
                p { code.key { (secret) } }
            }
        }
    }
}

async fn render(
    context: &Context,
    problems: &[Problem],
    typed: &Typed,
    made: Option<Markup>,
) -> Response {
    let ui = Ui::current();
    let list = match context.state.db.read(tokens::list).await {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(list) => list,
    };
    let sites = match context.state.db.read(tokens::sites).await {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(sites) => sites,
    };
    let choices = match choices(context, &ui).await {
        Err(error) => return server_error(error),
        Ok(choices) => choices,
    };
    let message = match context.query.get("notice") {
        Some("revoked") => Some(Text::TokenRevokedNotice),
        _ => None,
    };
    let at = now();
    let base = match super::email_links::full_link(&context.state, "").await {
        Some(base) => base,
        None => context.host.as_ref().map_or_else(
            || ui.t(Text::TokenYourAddress).into_owned(),
            |host| ["http://", host.as_str()].concat(),
        ),
    };
    let ticked = |value: &str| typed.grants.iter().any(|grant| grant == value);
    // Boxes in their groups, in the order they came.
    let mut boxes: Vec<(String, Vec<Checkbox>)> = Vec::new();
    for (group, value, label) in &choices.boxes {
        let checkbox = Checkbox {
            value: value.clone(),
            label: label.clone(),
            checked: ticked(value),
        };
        match boxes.last_mut() {
            Some((heading, list)) if heading == group => list.push(checkbox),
            _ => boxes.push((group.clone(), vec![checkbox])),
        }
    }
    let can_change = crate::web::pages::common::two_step(context);
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::TokensTitle), crate::web::ui::PageHead::lead(ui.t(Text::TokensIntro)).more(ui.t(Text::TokensIntroMore)).id("tokens-heading")))
        @if let Some(message) = message {
            (notice(&ui, NoticeKind::Done, message))
        }
        @if let Some(made) = made { (made) }
        @if !can_change {
            (crate::web::ui::two_factor_gate(&ui, Text::TokensNeedTwoStep))
        }
        (crate::web::ui::gated(&ui, can_change, html! {
        @if list.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::TokensNone, Text::TokensNoneHow, None))
        } @else {
            (table_box("tokens-heading", html! {
                table {
                    thead { tr {
                        th scope="col" { (ui.t(Text::TokenNameColumn)) }
                        th scope="col" { (ui.t(Text::TokenSiteColumn)) }
                        th scope="col" { (ui.t(Text::TokenUsedColumn)) }
                        th scope="col" { (ui.t(Text::TokenStateColumn)) }
                    } }
                    tbody {
                        @for token in &list {
                            tr {
                                th scope="row" { (token.name) }
                                td {
                                    @match &token.site_address {
                                        Some(address) => (address),
                                        None => {
                                            (ui.t(Text::TokenProgramWord))
                                            @if let Some(url) = &token.events_url {
                                                br; (ui.t(Text::TokenEventsToWord)) (' ') code { (url) }
                                                @if let (Some(at), Some(result)) = (token.last_event_at, &token.last_event_result) {
                                                    @let when = Moment::in_zone(at, &ui.time_zone);
                                                    br; time datetime=(when.machine) { (when.shown) } (' ') ("·") (' ') (result)
                                                }
                                            }
                                        }
                                    }
                                }
                                td {
                                    @match token.last_used_at {
                                        None => (ui.t(Text::TokenNeverUsed)),
                                        Some(used) => {
                                            @let when = Moment::in_zone(used, &ui.time_zone);
                                            time datetime=(when.machine) { (when.shown) }
                                            @if let Some(from) = &token.last_used_from {
                                                (' ') ("·") (' ') (from)
                                            }
                                        }
                                    }
                                }
                                td {
                                    @if token.revoked_at.is_some() {
                                        (ui.t(Text::TokenRevokedState))
                                    } @else if token.expires_at.is_some_and(|ends| ends <= at) {
                                        (ui.t(Text::TokenExpiredState))
                                    } @else {
                                        (ui.t(Text::TokenActiveState))
                                        @if let Some(ends) = token.expires_at {
                                            @let when = Moment::in_zone(ends, &ui.time_zone);
                                            (' ') (ui.t(Text::TokenUntilWord)) (' ')
                                            time datetime=(when.machine) { (when.shown) }
                                        }
                                        form method="post" action=(ADMIN_TOKENS_REVOKE) {
                                            (hidden_field("id", &token.id.to_string()))
                                            (secondary_button(&ui, Text::TokenRevokeButton, Some((Text::ForName, &token.name))))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }))
        }

        (crate::web::ui::section(&ui, "token-make", Text::TokenMakeHeading, None, html! {
            @if sites.is_empty() {
                p { (ui.t(Text::TokenNoSites)) }
            } @else {
                (crate::web::ui::add_form(&ui, Text::TokenMakeButton, !problems.is_empty() && typed.kind == "site", html! {
                        form method="post" action=(ADMIN_TOKENS) novalidate {
                        (hidden_field("kind", "site"))
                        (name_and_days(&ui, problems, typed, "site"))
                        div.field {
                            label.label for="site" { (ui.t(Text::TokenSiteLabel)) }
                            select.text-input #site name="site" {
                                @for (id, address) in &sites {
                                    option value=(id) selected[typed.site == id.to_string()] { (address) }
                                }
                            }
                        }
                        (submit_button(&ui, Text::TokenMakeButton))
                    }
                }))
            }
        }))
        (crate::web::ui::section(&ui, "token-how", Text::TokenHowHeading, None, html! {
            p { (ui.t(Text::TokenHowBody)) }
            pre { code { (tokens::curl_example(&base, &ui.t(Text::TokenSiteAddressWord))) } }
            p.hint { (ui.t(Text::TokenFromAnywhere)) }
        }))

        (crate::web::ui::section(&ui, "program", Text::TokenProgramHeading, Some(html! { (ui.t(Text::TokenProgramIntro)) }), html! {
            (crate::web::ui::add_form(&ui, Text::TokenMakeProgramButton, !problems.is_empty() && typed.kind == "program", html! {
                    form method="post" action=(ADMIN_TOKENS) novalidate {
                    (hidden_field("kind", "program"))
                    (name_and_days(&ui, problems, typed, "program"))
                    (grouped_checkboxes(&ui, "grant", "grant", Text::TokenGrantsLegend, &boxes, Text::TokenNothingToGrant))
                    p.hint { (ui.t(Text::TokenNoIntrusionAlerts)) }
                    @if let Some(problem) = problem_for(problems, "grant") {
                        (crate::web::ui::field_problem(&ui, None, problem))
                    }
                    (text_field(&ui, &TextField {
                        name: "events_url",
                        label: Text::TokenEventsUrlLabel,
                        hint: Some(Text::TokenEventsUrlHint),
                        value: &typed.events_url,
                        problem: problem_for(problems, "events_url"),
                        autocomplete: "off",
                        input: InputKind::Code,
                    }))
                    (submit_button(&ui, Text::TokenMakeProgramButton))
                }
            }))
            p { (ui.t(Text::TokenApiDocs)) }
        }))
        }))
    };
    page(&ui, Text::TokensTitle, !problems.is_empty(), main)
}

/// The name and "works for days" boxes, shared by both forms (the typed
/// values only show again on the form that was sent).
fn name_and_days(ui: &Ui, problems: &[Problem], typed: &Typed, kind: &str) -> Markup {
    let mine = typed.kind == kind;
    let (name_id, days_id) = if kind == "site" {
        ("name", "days")
    } else {
        ("program_name", "program_days")
    };
    html! {
        (text_field(ui, &TextField {
            name: name_id,
            label: Text::TokenNameLabel,
            hint: Some(if kind == "site" { Text::TokenNameHint } else { Text::TokenProgramNameHint }),
            value: if mine { &typed.name } else { "" },
            problem: if mine { problem_for(problems, name_id) } else { None },
            autocomplete: "off",
            input: InputKind::Text,
        }))
        (text_field(ui, &TextField {
            name: days_id,
            label: Text::TokenDaysLabel,
            hint: Some(Text::TokenDaysHint),
            value: if mine { &typed.days } else { "" },
            problem: if mine { problem_for(problems, days_id) } else { None },
            autocomplete: "off",
            input: InputKind::Digits,
        }))
    }
}

/// `GET /admin/tokens`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    render(&context, &[], &Typed::default(), None).await
}

/// `POST /admin/tokens`: makes one (two-step), shown once on the answer.
pub async fn make(who: TwoStepAdminSession, HighRisk(posted): HighRisk) -> Response {
    let Posted { context, answers } = posted;
    let program = answer(&answers, "kind") == "program";
    let pick = |site: &str, other: &str| {
        answer(&answers, if program { other } else { site })
            .trim()
            .to_string()
    };
    let typed = Typed {
        kind: if program { "program" } else { "site" }.to_string(),
        name: pick("name", "program_name"),
        site: answer(&answers, "site").to_string(),
        days: pick("days", "program_days"),
        grants: answers.all("grant").map(str::to_string).collect(),
        events_url: answer(&answers, "events_url").trim().to_string(),
    };
    let mut problems = Vec::new();
    if !tokens::name_ok(&typed.name) {
        problems.push(Problem {
            field: if program { "program_name" } else { "name" },
            text: Text::TokenNameProblem,
        });
    }
    let days: Option<i64> = match typed.days.as_str() {
        "" => None,
        days => match days.parse::<i64>() {
            Ok(days) if (1..=3650).contains(&days) => Some(days),
            _ => {
                problems.push(Problem {
                    field: if program { "program_days" } else { "days" },
                    text: Text::TokenDaysProblem,
                });
                None
            }
        },
    };
    let ui = Ui::current();
    // A program's grants: only from the offered list.
    let offered = match choices(&context, &ui).await {
        Err(error) => return server_error(error),
        Ok(choices) => choices.boxes,
    };
    let grants: Vec<Grant> = typed
        .grants
        .iter()
        .filter(|value| offered.iter().any(|(_, offer, _)| offer == *value))
        .filter_map(|value| tokens::grant_from_value(value))
        .collect();
    let hears = grants
        .iter()
        .any(|grant| grant.capability == Capability::HearEvents);
    if program {
        if grants.is_empty() {
            problems.push(Problem {
                field: "grant",
                text: Text::TokenGrantsProblem,
            });
        }
        if hears && !tokens::events_url_ok(&typed.events_url) {
            problems.push(Problem {
                field: "events_url",
                text: Text::TokenEventsUrlProblem,
            });
        }
    }
    let site: Option<i64> = if program {
        None
    } else {
        match typed.site.parse::<i64>() {
            Ok(site) => Some(site),
            Err(_) => return redirect(ADMIN_TOKENS),
        }
    };
    if !problems.is_empty() {
        return render(&context, &problems, &typed, None).await;
    }
    let events_secret = if program && hears {
        match crate::gitpublish::new_secret() {
            Some(secret) => Some(secret),
            None => return server_error(crate::auth::AuthError::Interrupted),
        }
    } else {
        None
    };
    let admin = who.as_admin();
    let (from, at, name) = (context.from, now(), typed.name.clone());
    let url = typed.events_url.clone();
    let sealer = context.state.auth.git_sealer();
    let secret_for_db = events_secret.clone();
    let made = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let shown_target = match site {
                Some(site) => match crate::gitpublish::site_address(&transaction, site)? {
                    Some(address) => address,
                    None => return Ok(None),
                },
                None => String::new(),
            };
            let power = if site.is_some() {
                Power::SiteUpload
            } else {
                Power::Program
            };
            let expires = days.map(|days| at + days * 24 * 60 * 60);
            let Some((id, token)) = tokens::make(
                &transaction,
                &name,
                power,
                site,
                admin.account_id().get(),
                expires,
                at,
            )?
            else {
                return Ok(None);
            };
            if site.is_none() {
                crate::capabilities::set_grants(&transaction, &Holder::Token(id), &grants, at)?;
                if let Some(secret) = &secret_for_db {
                    let Ok(sealed) = sealer.seal(id, tokens::EVENTS_SECRET, secret) else {
                        return Ok(None);
                    };
                    tokens::set_events(&transaction, id, &url, &sealed)?;
                }
            }
            record_admin_change(
                &transaction,
                at,
                &admin,
                Event::SettingChanged,
                tokens::LOG_SUBJECT,
                Some((
                    "",
                    &if site.is_some() {
                        tokens::log_words(&name, &shown_target)
                    } else {
                        tokens::program_log_words(&name, &grants, &url)
                    },
                )),
                from,
            )?;
            // A Co-Admin making a token: the Admin is told (#128), as for
            // revoking one of theirs.
            crate::auth::tell_admin(&transaction, admin.account_id(), at, |co_admin| {
                tokens::made_subject(co_admin, &name)
            })?;
            transaction.commit()?;
            Ok(Some(token))
        })
        .await;
    match made {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => redirect(ADMIN_TOKENS),
        Ok(Some(token)) => {
            let shown = made_notice(&ui, &typed.name, &token, events_secret.as_deref());
            render(&context, &[], &Typed::default(), Some(shown)).await
        }
    }
}

/// `POST /admin/tokens/revoke` (two-step).
pub async fn revoke(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_TOKENS);
    };
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            // Whose it was, to tell the Admin when a Co-Admin revokes theirs.
            let owners = tokens::admins_token_revoked_by(&transaction, id, admin.account_id())?;
            if let Some(name) = tokens::revoke(&transaction, id, at)? {
                if let Some(by) = owners {
                    crate::events::record(
                        &transaction,
                        crate::events::EventKind::CoAdminAction,
                        &tokens::revoked_subject(&by, &name),
                        at,
                    )?;
                }
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    tokens::LOG_SUBJECT,
                    Some((name.as_str(), "")),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(())
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_TOKENS, "?notice=revoked"].concat()),
    }
}
