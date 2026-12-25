//! Settings → Notifications (step 38, `f65`): where alerts go, which ones each
//! place gets, a test button, and the switch for asking a domain registry.

use axum::response::Response;
use maud::{Markup, html};

use crate::alerts::quiet::{self, words};
use crate::alerts::{self, Destination};
use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::events::EventKind;
use crate::web::clock::Moment;
use crate::web::pages::common::{
    ADMIN_ALERTS_PAGE, ADMIN_ALERTS_SAVE, ADMIN_MONITOR_MAINTENANCE, answer, problem_for, redirect,
    server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    Checkbox, InputKind, NoticeKind, Problem, TextField, Ui, folded_checkboxes, hidden_field,
    notice, notice_with, page, problem_list, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// The alerts offered, in the order shown, and those ticked for a new place.
const OFFERED: [EventKind; 52] = [
    EventKind::ReportNew,
    EventKind::CertExpiring,
    EventKind::DomainExpiring,
    EventKind::AdminSignIn,
    EventKind::CoAdminAction,
    EventKind::FailedSignIns,
    EventKind::BackupFailed,
    EventKind::BackupStale,
    EventKind::AppDown,
    EventKind::AppUp,
    EventKind::AppSlow,
    EventKind::MediaRequest,
    EventKind::EdgeWarning,
    EventKind::AppOpened,
    EventKind::MemberJoined,
    EventKind::MemberExpired,
    EventKind::MachineWarning,
    EventKind::MachineCleared,
    EventKind::HostRestarted,
    EventKind::DiskFullSoon,
    EventKind::SecurityUpdates,
    EventKind::AppUpdates,
    EventKind::UpdatePutBack,
    EventKind::UpdateBroken,
    EventKind::StackPutBack,
    EventKind::StackWaiting,
    EventKind::ContainerJobFailed,
    EventKind::NewBottleship,
    EventKind::BottleshipDown,
    EventKind::WeeklySummary,
    EventKind::CloudflareProblem,
    EventKind::CloudflareAddress,
    EventKind::DeviceNew,
    EventKind::DeviceChanged,
    EventKind::DevicePortNew,
    EventKind::DeviceGone,
    EventKind::DeviceCertificate,
    EventKind::DeviceExposed,
    EventKind::LinkSlowed,
    EventKind::InternetOut,
    EventKind::DeviceOffline,
    EventKind::NumberAlert,
    EventKind::NumberCleared,
    EventKind::ContainerAlert,
    EventKind::CameraZone,
    EventKind::HeartbeatLate,
    EventKind::HeartbeatBack,
    EventKind::HeartbeatFailed,
    EventKind::HeartbeatStuck,
    EventKind::IntrusionAlert,
    EventKind::SuricataStopped,
    EventKind::SuricataBack,
];
pub(super) const TICKED_FOR_NEW: [EventKind; 28] = [
    // Someone asked the admins for something (#468).
    EventKind::ReportNew,
    EventKind::CertExpiring,
    EventKind::DomainExpiring,
    EventKind::AdminSignIn,
    EventKind::CoAdminAction,
    EventKind::FailedSignIns,
    EventKind::BackupFailed,
    EventKind::BackupStale,
    EventKind::MachineWarning,
    // The owner's picks (0.0.6): these four on, the rest of them off.
    EventKind::HostRestarted,
    EventKind::DiskFullSoon,
    EventKind::SecurityUpdates,
    EventKind::NewBottleship,
    EventKind::UpdatePutBack,
    EventKind::UpdateBroken,
    EventKind::StackPutBack,
    EventKind::StackWaiting,
    EventKind::ContainerJobFailed,
    // An admin who makes a rule wants to hear it (step 49c).
    EventKind::NumberAlert,
    EventKind::NumberCleared,
    // An admin who makes a container rule wants to hear it (C6).
    EventKind::ContainerAlert,
    // An app without its sign-in is urgent (0.0.6).
    EventKind::AppOpened,
    // An admin who picks a camera's zone wants to hear it (0.0.6).
    EventKind::CameraZone,
    EventKind::HeartbeatLate,
    EventKind::HeartbeatFailed,
    EventKind::HeartbeatStuck,
    // Step 50b: only alerts at or above the Security page's floor (high
    // only by default), so ticked; Suricata coming back isn't.
    EventKind::IntrusionAlert,
    EventKind::SuricataStopped,
];

/// The kinds that belong to intrusion alerts: not offered while that
/// feature is switched off (#301).
const SECURITY_KINDS: [EventKind; 3] = [
    EventKind::IntrusionAlert,
    EventKind::SuricataStopped,
    EventKind::SuricataBack,
];

/// The groups whose alerts only a machine's Ghostship sends.
const GHOSTSHIP_GROUPS: [crate::events::EventGroup; 2] = [
    crate::events::EventGroup::Machines,
    crate::events::EventGroup::Intrusions,
];

/// Whether a kind is shown as a box now.
fn offered_now(ui: &Ui, kind: &EventKind) -> bool {
    ui.shell.features.security || !SECURITY_KINDS.contains(kind)
}

/// The hidden kinds that are ticked, kept as they are by hidden fields so
/// saving the form while intrusion alerts are off does not drop them.
fn kept_hidden(ui: &Ui, ticked: &[String]) -> Markup {
    html! {
        @for kind in SECURITY_KINDS.iter().filter(|kind| !offered_now(ui, kind)) {
            @if ticked.iter().any(|key| key == kind.key()) {
                (hidden_field("kind", kind.key()))
            }
        }
    }
}

/// The offered kinds as boxes, in their groups (#201).
fn boxes(ui: &Ui, ticked: &[String]) -> Vec<(String, Vec<Checkbox>)> {
    crate::events::EventGroup::ALL
        .into_iter()
        .map(|group| {
            let boxes = OFFERED
                .iter()
                .filter(|kind| kind.group() == group && offered_now(ui, kind))
                .map(|kind| Checkbox {
                    value: kind.key().to_string(),
                    label: ui.t(super::admin_tokens::kind_words(*kind)).into_owned(),
                    checked: ticked.iter().any(|key| key == kind.key()),
                })
                .collect();
            let name = ui.t(super::admin_tokens::group_words(group)).into_owned();
            // Chosen ahead is fine, but say they stay quiet until a machine
            // with Ghostship is added (2026-11-28).
            let mut heading = name;
            if !ui.shell.ghostship.paired && GHOSTSHIP_GROUPS.contains(&group) {
                heading.extend([' ', '(']);
                heading.push_str(&ui.t(Text::AlertsGroupNeedsGhostship));
                heading.push(')');
            }
            (heading, boxes)
        })
        .collect()
}

fn ticked(answers: &crate::web::form::FormAnswers) -> Vec<EventKind> {
    answers
        .all("kind")
        .filter_map(EventKind::from_key)
        .filter(|kind| OFFERED.contains(kind))
        .collect()
}

/// What was typed in the Add form when the page is drawn again after it was
/// sent: the address, the kinds as they were ticked (not the defaults), and
/// how a test went.
#[derive(Default)]
struct Draft {
    address: String,
    /// The kinds ticked when the form was sent; `None` for a fresh form.
    ticks: Option<Vec<String>>,
    /// How "Send a test first" went, shown above the buttons.
    tried: Option<(NoticeKind, Text, String)>,
}

impl Draft {
    /// What the form held when it was sent.
    fn sent(answers: &crate::web::form::FormAnswers, address: &str) -> Self {
        Self {
            address: address.to_string(),
            ticks: Some(
                ticked(answers)
                    .iter()
                    .map(|kind| kind.key().to_string())
                    .collect(),
            ),
            tried: None,
        }
    }
}

/// A reason or an address inside a sentence: no full stop of its own, so the
/// sentence's one doesn't make "..".
fn inside_sentence(text: &str) -> String {
    text.trim().trim_end_matches('.').trim_end().to_string()
}

async fn render(
    context: &Context,
    problems: &[Problem],
    draft: &Draft,
    message: Option<(NoticeKind, Text)>,
    owner: bool,
) -> Response {
    let typed = draft.address.as_str();
    let saved = match context.state.db.read(alerts::list).await {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(saved) => saved,
    };
    let domain_on = context
        .state
        .db
        .read(|db| {
            rusqlite::OptionalExtension::optional(db.query_row(
                alerts::checks::SETTING_QUERY,
                [alerts::checks::DOMAIN_CHECK_SETTING],
                |row| row.get::<_, String>(0),
            ))
        })
        .await
        .ok()
        .flatten()
        .is_some_and(|value| value == "1");
    let at = now();
    let quiet = match context.state.db.read(move |db| quiet::now(db, at)).await {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(quiet) => quiet,
    };
    let rules = match context
        .state
        .db
        .read(move |db| super::alert_rules::read(db, at))
        .await
    {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(rules) => rules,
    };
    let ui = Ui::current();
    let new_ticks: Vec<String> = draft.ticks.clone().unwrap_or_else(|| {
        TICKED_FOR_NEW
            .iter()
            .map(|kind| kind.key().to_string())
            .collect()
    });
    let can_change = crate::web::pages::common::two_step(context);
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::AlertsTitle), crate::web::ui::PageHead::lead(ui.t(Text::AlertsIntro)).more(ui.t(Text::AlertsIntroMore))))
        // Everything that can alert you comes first (2026-12-18).
        (super::alert_rules::section(&ui, &rules, domain_on))
        (crate::web::ui::gated(&ui, can_change || !owner, quiet_part(&ui, &quiet, owner, context.query.get("notice") == Some("quiet_refused"))))
        // C6: what makes a container alert is set on its own page.
        p { a href=(super::admin_container_alerts::PAGE) { (crate::machines::words::CONTAINER_ALERT_RULES) } }
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if !can_change {
            (crate::web::ui::two_factor_gate(&ui, Text::AlertsNeedTwoStep))
        }
        (crate::web::ui::gated(&ui, can_change, html! {
        @if saved.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::AlertsNone, Text::AlertsNoneHow, Some("#alerts-add")))
        }
        @for place in &saved {
            (place_item(&ui, place, owner))
        }
        (crate::web::ui::section(&ui, "alerts-add", Text::AlertsAddHeading, None, html! {
            form method="post" action=(ADMIN_ALERTS_SAVE) novalidate {
                (service_choice(&ui, service_of(typed)))
                (text_field(&ui, &TextField {
                    name: "address",
                    label: Text::AlertsAddressLabel,
                    hint: None,
                    value: typed,
                    problem: problem_for(problems, "address"),
                    autocomplete: "off",
                    input: InputKind::Code,
                }))
                (folded_checkboxes(&ui, "kind-new", "kind", Text::AlertsKindsLegend, &boxes(&ui, &new_ticks)))
                (kept_hidden(&ui, &new_ticks))
                // How the test went, right above the buttons that were pressed;
                // the script moves the focus here (data-outcome).
                @if let Some((kind, text, value)) = &draft.tried {
                    @let notice = notice_with(&ui, *kind, *text, value);
                    div data-outcome="" role="alert" tabindex="-1" { (notice) }
                }
                // Add is first, so Enter in the box adds; the test sends one
                // alert to what is typed and saves nothing.
                button.button type="submit" name="do" value="add" { (ui.t(Text::AlertsAddButton)) }
                button.button.button-secondary type="submit" name="do" value="try" { (ui.t(Text::AlertsTryButton)) }
            }
        }))
        (crate::web::ui::section(&ui, "alerts-domain", Text::AlertsDomainHeading, None, html! {
            p { (ui.t(Text::AlertsDomainBody)) }
            // What is set now, in words, before the button that changes it (#234).
            p { strong { (ui.t(if domain_on { Text::AlertsDomainNowOn } else { Text::AlertsDomainNowOff })) } }
            form method="post" action=(ADMIN_ALERTS_SAVE) {
                (hidden_field("do", "domain"))
                (hidden_field("on", if domain_on { "0" } else { "1" }))
                (secondary_button(&ui, if domain_on { Text::AlertsDomainOff } else { Text::AlertsDomainOn }, None))
            }
        }))
        }))
    };
    page(&ui, Text::AlertsTitle, !problems.is_empty(), main)
}

/// Quiet hours (mockup approved 2026-12-23): a line of the night, drawn and
/// dragged by a script, over plain fields that do everything without one. The
/// Admin's alone to change, like the places: a Co-Admin could hide their own
/// actions with it (#126).
fn quiet_part(ui: &Ui, now: &quiet::Now, owner: bool, refused: bool) -> Markup {
    let quiet = &now.quiet;
    let zone = now.zone.iana_name().unwrap_or(crate::uptime::words::UTC);
    let time = |name: &str, label: &str, minutes: i64| {
        html! {
            div.field {
                label.label for=(name) { (label) }
                input.text-input id=(name) type="time" name=(name) value=(quiet::clock(minutes)) required autocomplete="off";
            }
        }
    };
    let grip = |end: &str, words: &str| {
        html! {
            button.quiet-grip type="button" role="slider" data-grip=(end) aria-label=(words)
                aria-valuemin="0" aria-valuemax="1439" {}
        }
    };
    html! {
        section.card.part.quiet-hours aria-labelledby="quiet-hours" {
            form method="post" action=(ADMIN_ALERTS_SAVE) {
                (hidden_field("do", "quiet"))
                fieldset.quiet-set disabled[!owner] {
                    div.quiet-top {
                        h2 #quiet-hours { (words::HEADING) }
                        div.choice.quiet-switch {
                            input type="checkbox" id="quiet-on" name="quiet_on" value="1" checked[quiet.on] autocomplete="off" aria-label=(words::USE);
                            label for="quiet-on" {
                                span.quiet-on-word { (ui.t(Text::SwitchOn)) }
                                span.quiet-off-word { (ui.t(Text::SwitchOff)) }
                            }
                        }
                    }
                    p { (words::LEAD) }
                    p.hint.quiet-off-note { (words::OFF) }
                    @if refused { p.notice.notice-important role="alert" { (words::REFUSED) } }
                    @if let Some(held) = now.held {
                        p.quiet-now {
                            (crate::web::shell::icon("moon"))
                            span { strong { (words::on_now(quiet)) } (' ') (words::held(held, quiet)) }
                        }
                    }
                    div.quiet-body {
                        // Drawn by the script: noon to noon, so a night is in one piece.
                        div.quiet-line hidden data-hours=(words::HOURS) data-minutes=(words::MINUTES) data-both=(words::HOURS_MINUTES) {
                            @for hour in 0..=8 {
                                i.quiet-hour aria-hidden="true" { span { (quiet::clock((12 + hour * 3) % 24 * 60)) } }
                            }
                            div.quiet-night {}
                            div.quiet-night {}
                            span.quiet-length aria-hidden="true" {
                                (crate::web::shell::icon("moon"))
                                span dir="auto" {}
                            }
                            (grip("from", words::START_GRIP))
                            (grip("to", words::END_GRIP))
                        }
                        div.quiet-row {
                            (time("quiet_from", words::FROM, quiet.start_minute))
                            (time("quiet_until", words::UNTIL, quiet.end_minute))
                            fieldset.field {
                                legend.label { (words::DAYS) }
                                div.quiet-days {
                                    @for (bit, day) in super::uptime_maintenance::DAYS.iter().enumerate() {
                                        label {
                                            input type="checkbox" name="quiet_day" value=(bit) checked[quiet.has_day(bit)] autocomplete="off";
                                            span { (ui.t(*day)) }
                                        }
                                    }
                                }
                            }
                        }
                        p.hint.quiet-zone data-next=(words::next_day("{}")) data-zone=(words::in_zone(zone)) data-same=(words::SAME) {
                            (words::zone_hint(quiet, zone))
                        }
                        @if let Some((day, lasts)) = now.change {
                            p.hint.quiet-change { (words::clock_change(day, lasts)) }
                        }
                        div.choice.quiet-urgent {
                            input type="checkbox" id="quiet-urgent" name="quiet_urgent" value="1" checked[quiet.urgent] autocomplete="off";
                            label for="quiet-urgent" { (words::URGENT) }
                        }
                        p.hint { (words::URGENT_HINT) }
                        p.quiet-end {
                            (crate::web::shell::icon("mail"))
                            span {
                                (words::END_BEFORE) (' ')
                                strong data-until { (quiet::clock(quiet.end_minute)) }
                                (' ') (words::END_AFTER)
                            }
                        }
                    }
                    @if owner { button.button type="submit" { (words::SAVE) } }
                }
            }
            @if !owner { p.hint { (words::OWNER_ONLY) } }
            p.hint { (words::NOT_MAINTENANCE) a href=(ADMIN_MONITOR_MAINTENANCE) { (words::MAINTENANCE_LINK) } "." }
            script src=(crate::web::assets::QUIET_HOURS_SCRIPT_PATH) defer {}
        }
    }
}

/// Quiet hours as sent.
fn quiet_sent(answers: &crate::web::form::FormAnswers) -> quiet::Quiet {
    quiet::Quiet {
        on: answer(answers, "quiet_on") == "1",
        weekdays: answers
            .all("quiet_day")
            .filter_map(|bit| bit.parse::<i64>().ok())
            .filter(|bit| (0..=6).contains(bit))
            .fold(0, |days, bit| days | 1 << bit),
        start_minute: quiet::minutes(answer(answers, "quiet_from")).unwrap_or(-1),
        end_minute: quiet::minutes(answer(answers, "quiet_until")).unwrap_or(-1),
        urgent: answer(answers, "quiet_urgent") == "1",
    }
}

/// The services an alert can go to, each with how to write its address.
const SERVICES: [(&str, Text, Text); 7] = [
    ("ntfy", Text::AlertsServiceNtfy, Text::AlertsHintNtfy),
    ("gotify", Text::AlertsServiceGotify, Text::AlertsHintGotify),
    (
        "discord",
        Text::AlertsServiceDiscord,
        Text::AlertsHintDiscord,
    ),
    ("slack", Text::AlertsServiceSlack, Text::AlertsHintSlack),
    ("matrix", Text::AlertsServiceMatrix, Text::AlertsHintMatrix),
    ("email", Text::AlertsServiceEmail, Text::AlertsHintEmail),
    ("json", Text::AlertsServiceJson, Text::AlertsHintJson),
];

/// Which service an address already typed is for, so a refused one shows
/// its example again. ntfy when nothing is typed.
fn service_of(typed: &str) -> &'static str {
    let starts = |words: &[&str]| words.iter().any(|word| typed.starts_with(word));
    if starts(&["gotify"]) {
        "gotify"
    } else if starts(&["https://discord"]) {
        "discord"
    } else if starts(&["https://hooks.slack"]) {
        "slack"
    } else if starts(&["matrix"]) {
        "matrix"
    } else if starts(&["mailto:"]) || (!typed.contains("://") && typed.contains('@')) {
        "email"
    } else if starts(&["json", "http"]) {
        "json"
    } else {
        "ntfy"
    }
}

/// First the service, then only that one's example (CSS shows the one
/// chosen). The choice itself isn't read: the address says where it goes.
fn service_choice(ui: &Ui, chosen: &str) -> Markup {
    html! {
        fieldset.field.alert-service {
            legend.label { (ui.t(Text::AlertsServiceLegend)) }
            div.pick {
                @for (key, name, _) in SERVICES {
                    @let id = ["service-", key].concat();
                    input type="radio" id=(id) name="service" value=(key) checked[key == chosen];
                    label for=(id) { (ui.t(name)) }
                }
            }
            @for (key, _, hint) in SERVICES {
                p.hint data-service=(key) { (ui.t(hint)) }
            }
        }
    }
}

/// One place alerts go. A Co-Admin may test it, never change or remove it
/// (#126): unticking their own actions would blind the Admin.
fn place_item(ui: &Ui, place: &alerts::Saved, owner: bool) -> Markup {
    let id = place.id.to_string();
    html! {
        section.message {
            h2 { (place.service) (' ') ("·") (' ') code { (place.shown) } }
            @if let Some(at) = place.last_sent_at {
                @let when = Moment::in_zone(at, &ui.time_zone);
                p.hint {
                    (ui.t(Text::AlertsLastWord)) (' ') time datetime=(when.machine) { (when.shown) }
                    (' ') ("·") (' ')
                    @match &place.last_problem {
                        None => (ui.t(Text::AlertsDelivered)),
                        Some(problem) => { (ui.t(Text::AlertsProblemWord)) (' ') code { (problem) } }
                    }
                }
            }
            @if owner {
                form method="post" action=(ADMIN_ALERTS_SAVE) {
                    (hidden_field("do", "kinds"))
                    (hidden_field("id", &id))
                    (folded_checkboxes(ui, &["kind-", id.as_str()].concat(), "kind", Text::AlertsKindsLegend, &boxes(ui, &place.kinds)))
                    (kept_hidden(ui, &place.kinds))
                    (submit_button(ui, Text::AlertsSaveKindsButton))
                }
            } @else {
                p.hint { (ui.t(Text::AlertsOwnerOnlyHint)) }
            }
            div.message-actions {
                form method="post" action=(ADMIN_ALERTS_SAVE) {
                    (hidden_field("do", "test"))
                    (hidden_field("id", &id))
                    (secondary_button(ui, Text::AlertsTestButton, Some((Text::ForName, &place.shown))))
                }
                @if owner {
                    form method="post" action=(ADMIN_ALERTS_SAVE) {
                        (hidden_field("do", "remove"))
                        (hidden_field("id", &id))
                        (secondary_button(ui, Text::AlertsRemoveButton, Some((Text::ForName, &place.shown))))
                    }
                }
            }
        }
    }
}

/// `GET /admin/notifications`.
/// Whether this admin is the Admin (the owner). Read the narrow way: a
/// problem reading it counts as a Co-Admin.
async fn is_owner(context: &Context, account: crate::auth::AccountId) -> bool {
    matches!(
        context
            .state
            .db
            .read(move |db| crate::auth::co_admin_name(db, account))
            .await,
        Ok(None)
    )
}

/// `GET /admin/monitor/firing`: the dropped Status, Alerts page. Saved links
/// go on: `?host=<id>` to that host's page, anything else here.
pub async fn old_status_alerts(_who: AdminSession, context: Context) -> Response {
    match context.query.get("host").filter(|id| !id.is_empty()) {
        Some(id) => redirect(&crate::web::pages::machines_tabs::tab_address(
            id,
            crate::web::pages::machines_tabs::Tab::Overview,
        )),
        None => redirect(ADMIN_ALERTS_PAGE),
    }
}

pub async fn show(who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("added") => Some((NoticeKind::Done, Text::AlertsAddedNotice)),
        Some("saved") => Some((NoticeKind::Done, Text::AlertsSavedNotice)),
        Some("removed") => Some((NoticeKind::Done, Text::AlertsRemovedNotice)),
        Some("test_sent") => Some((NoticeKind::Done, Text::AlertsTestSentNotice)),
        Some("test_failed") => Some((NoticeKind::Important, Text::AlertsTestFailedNotice)),
        Some("quiet_refused") => None,
        Some("owner_only") => Some((NoticeKind::Important, Text::AlertsOwnerOnlyNotice)),
        _ => None,
    };
    let owner = is_owner(&context, who.account_id()).await;
    render(&context, &[], &Draft::default(), message, owner).await
}

/// `POST /admin/notifications/save`: add, change kinds, test, remove, the
/// domain switch. Two-step and "Confirm it's you"; changes are logged.
/// Changing or removing a place is the Admin's alone, and the Admin is told
/// of a Co-Admin's other changes (#126).
pub async fn save(who: TwoStepAdminSession, posted: Posted) -> Response {
    // A test and the domain warning open nothing (#636). Where alerts go, and
    // which ones, does ask.
    let safe = matches!(answer(&posted.answers, "do"), "test" | "domain");
    let posted = match crate::web::confirm::confirmed_unless(posted, safe).await {
        Ok(posted) => posted,
        Err(page) => return page,
    };
    let Posted { context, answers } = posted;
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let id: Option<i64> = answer(&answers, "id").parse().ok();
    let action = answer(&answers, "do").to_string();
    if action == "test" {
        let Some(id) = id else {
            return redirect(ADMIN_ALERTS_PAGE);
        };
        let sealer = context.state.auth.git_sealer();
        let found = context
            .state
            .db
            .read(move |db| alerts::opened(db, &sealer, id))
            .await;
        let Ok(Some(destination)) = found else {
            return redirect(ADMIN_ALERTS_PAGE);
        };
        let problem =
            alerts::send(&destination, &alerts::test_alert(), &context.state.mail, 1).await;
        let ok = problem.is_none();
        let _ = context
            .state
            .db
            .call(move |db| alerts::note(db, id, problem.as_deref(), at))
            .await;
        return redirect(
            &[
                ADMIN_ALERTS_PAGE,
                if ok {
                    "?notice=test_sent"
                } else {
                    "?notice=test_failed"
                },
            ]
            .concat(),
        );
    }
    // Try a place before keeping it: one test alert to what is typed, the
    // answer on this page with the address still in its box, nothing saved.
    if action == "try" {
        let typed = answer(&answers, "address").trim().to_string();
        let owner = is_owner(&context, admin.account_id()).await;
        let Some(destination) = Destination::parse(&typed) else {
            let problem = Problem {
                field: "address",
                text: Text::AlertsAddressProblem,
            };
            let draft = Draft::sent(&answers, &typed);
            return render(&context, &[problem], &draft, None, owner).await;
        };
        let mut draft = Draft::sent(&answers, &typed);
        draft.tried = Some(
            match alerts::send(&destination, &alerts::test_alert(), &context.state.mail, 1).await {
                None => (
                    NoticeKind::Done,
                    Text::AlertsTrySentNotice,
                    inside_sentence(&destination.shown()),
                ),
                Some(why) => (
                    NoticeKind::Important,
                    Text::AlertsTryFailedNotice,
                    inside_sentence(&why),
                ),
            },
        );
        return render(&context, &[], &draft, None, owner).await;
    }
    let mut destination = None;
    let typed = answer(&answers, "address").trim().to_string();
    if action == "add" {
        destination = Destination::parse(&typed);
        if destination.is_none() {
            let problem = Problem {
                field: "address",
                text: Text::AlertsAddressProblem,
            };
            let owner = is_owner(&context, admin.account_id()).await;
            let draft = Draft::sent(&answers, &typed);
            return render(&context, &[problem], &draft, None, owner).await;
        }
    }
    let kinds = ticked(&answers);
    let on = answer(&answers, "on") == "1";
    let quiet = quiet_sent(&answers);
    let sealer = context.state.auth.git_sealer();
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let co_admin = crate::auth::co_admin_name(&transaction, admin.account_id())?;
            if co_admin.is_some() && matches!(action.as_str(), "kinds" | "remove" | "quiet") {
                return Ok(Some(("owner_only", None)));
            }
            let (said, words) = match (action.as_str(), id, &destination) {
                ("add", _, Some(destination)) => {
                    if !alerts::add_sealed(&transaction, &sealer, destination, &typed, &kinds, at)?
                    {
                        return Ok(None);
                    }
                    ("added", destination.shown())
                }
                ("kinds", Some(id), _) => {
                    if !alerts::set_kinds(&transaction, id, &kinds)? {
                        return Ok(None);
                    }
                    ("saved", alerts::kinds_words(&kinds))
                }
                ("remove", Some(id), _) => match alerts::remove(&transaction, id)? {
                    Some(shown) => ("removed", shown),
                    None => return Ok(None),
                },
                ("quiet", _, _) => {
                    if !quiet::set(&transaction, &quiet)? {
                        return Ok(Some(("quiet_refused", None)));
                    }
                    ("saved", words::log(&quiet))
                }
                ("domain", _, _) => {
                    alerts::checks::set_domain_check(&transaction, on)?;
                    ("saved", alerts::checks::domain_check_words(on))
                }
                _ => return Ok(None),
            };
            record_admin_change(
                &transaction,
                at,
                &admin,
                Event::SettingChanged,
                alerts::LOG_SUBJECT,
                Some(("", &words)),
                from,
            )?;
            crate::auth::tell_admin(&transaction, admin.account_id(), at, |co_admin| {
                alerts::co_admin_words(co_admin, &words)
            })?;
            transaction.commit()?;
            Ok(Some((said, watching(db, &sealer, at))))
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => redirect(ADMIN_ALERTS_PAGE),
        Ok(Some((said, watching))) => {
            tell_watcher(&context, watching);
            redirect(&[ADMIN_ALERTS_PAGE, "?notice=", said].concat())
        }
    }
}

/// The watcher machine and what it should know now.
pub(super) type Watching = Option<(String, ghostship_proto::WatchRequest)>;

/// The watcher machine's copy follows a change (step 44f): a removed or
/// unticked service is gone from it too. Called once that is saved, so a
/// problem here is logged, not shown.
pub(super) fn watching(
    db: &rusqlite::Connection,
    sealer: &crate::auth::GitSealer,
    at: i64,
) -> Watching {
    let read = || -> rusqlite::Result<_> {
        Ok(match crate::machines::watcher(db)? {
            Some(machine) => {
                let request = crate::machines::watch_request(db, sealer, &machine, at)?;
                Some((machine, request))
            }
            None => None,
        })
    };
    read().unwrap_or_else(|error| {
        crate::web::log_problem(&crate::auth::AuthError::Sql(error));
        None
    })
}

pub(super) fn tell_watcher(context: &Context, watching: Watching) {
    if let Some((machine, request)) = watching {
        // Not connected now: it gets the new copy when it connects.
        crate::machines::Hub::new(context.state.db.clone())
            .send(&machine, ghostship_proto::ToGhostship::Watch(request));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ghostships_alerts_can_be_chosen() {
        for kind in [
            EventKind::MachineWarning,
            EventKind::MachineCleared,
            EventKind::UpdatePutBack,
            EventKind::UpdateBroken,
        ] {
            assert!(OFFERED.contains(&kind), "{}", kind.key());
        }
        assert!(TICKED_FOR_NEW.iter().all(|kind| OFFERED.contains(kind)));
    }

    #[test]
    fn a_reason_ending_in_a_full_stop_does_not_double_it() {
        assert_eq!(inside_sentence("refused."), "refused");
        assert_eq!(inside_sentence("\ttimeout\n"), "timeout");
        assert_eq!(inside_sentence("room.example.org"), "room.example.org");
    }
}
