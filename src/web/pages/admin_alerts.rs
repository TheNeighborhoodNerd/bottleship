//! Settings → Notifications (step 38, `f65`): where alerts go, which ones each
//! place gets, a test button, and the switch for asking a domain registry.

use axum::response::Response;
use maud::{Markup, html};

use crate::alerts::{self, Destination};
use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::events::EventKind;
use crate::web::clock::Moment;
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_ALERTS_PAGE, ADMIN_ALERTS_SAVE, answer, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    Checkbox, InputKind, NoticeKind, Problem, TextField, Ui, folded_checkboxes, hidden_field,
    notice, notice_with, page, problem_list, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// The alerts offered, in the order shown, and those ticked for a new place.
const OFFERED: [EventKind; 39] = [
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
    EventKind::EdgeWarning,
    EventKind::MemberJoined,
    EventKind::MemberExpired,
    EventKind::MachineWarning,
    EventKind::MachineCleared,
    EventKind::UpdatePutBack,
    EventKind::UpdateBroken,
    EventKind::StackPutBack,
    EventKind::StackWaiting,
    EventKind::ContainerJobFailed,
    EventKind::BottleshipDown,
    EventKind::CloudflareProblem,
    EventKind::CloudflareAddress,
    EventKind::DeviceNew,
    EventKind::DeviceChanged,
    EventKind::DevicePortNew,
    EventKind::DeviceGone,
    EventKind::DeviceCertificate,
    EventKind::DeviceExposed,
    EventKind::NumberAlert,
    EventKind::NumberCleared,
    EventKind::ContainerAlert,
    EventKind::HeartbeatLate,
    EventKind::HeartbeatBack,
    EventKind::HeartbeatFailed,
    EventKind::HeartbeatStuck,
    EventKind::IntrusionAlert,
    EventKind::SuricataStopped,
    EventKind::SuricataBack,
];
const TICKED_FOR_NEW: [EventKind; 22] = [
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
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::AlertsTitle), crate::web::ui::PageHead::lead(ui.t(Text::AlertsIntro)).more(ui.t(Text::AlertsIntroMore))))
        // Everything that can alert you comes first (2026-12-18).
        (super::alert_rules::section(&ui, &rules, domain_on))
        // C6: what makes a container alert is set on its own page.
        p { a href=(super::admin_container_alerts::PAGE) { (crate::machines::words::CONTAINER_ALERT_RULES) } }
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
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
    };
    page(&ui, Text::AlertsTitle, !problems.is_empty(), main)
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
pub async fn save(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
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
    let sealer = context.state.auth.git_sealer();
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let co_admin = crate::auth::co_admin_name(&transaction, admin.account_id())?;
            if co_admin.is_some() && matches!(action.as_str(), "kinds" | "remove") {
                return Ok(Some(("owner_only", None)));
            }
            let (said, words) = match (action.as_str(), id, &destination) {
                ("add", _, Some(destination)) => {
                    let id = alerts::add(&transaction, destination, &kinds, at)?;
                    let Ok(sealed) = sealer.seal(id, alerts::SEALED, &typed) else {
                        return Ok(None);
                    };
                    alerts::set_sealed(&transaction, id, &sealed)?;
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
            // The watcher machine's copy follows (step 44f): a removed or
            // unticked service is gone from it too.
            // Saved already: a problem here is logged, not shown.
            let watching = (|| -> rusqlite::Result<_> {
                Ok(match crate::machines::watcher(db)? {
                    Some(machine) => {
                        let request = crate::machines::watch_request(db, &sealer, &machine, at)?;
                        Some((machine, request))
                    }
                    None => None,
                })
            })()
            .unwrap_or_else(|error| {
                crate::web::log_problem(&crate::auth::AuthError::Sql(error));
                None
            });
            Ok(Some((said, watching)))
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => redirect(ADMIN_ALERTS_PAGE),
        Ok(Some((said, watching))) => {
            if let Some((machine, request)) = watching {
                // Not connected now: it gets the new copy when it connects.
                crate::machines::Hub::new(context.state.db.clone())
                    .send(&machine, ghostship_proto::ToGhostship::Watch(request));
            }
            redirect(&[ADMIN_ALERTS_PAGE, "?notice=", said].concat())
        }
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
