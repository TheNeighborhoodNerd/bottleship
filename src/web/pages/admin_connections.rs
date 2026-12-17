//! Settings → Apps (step 29, `f108`; one page with tabs since 2026-12-14:
//! Connected, Found, On dashboards, Built in): each app set up once. The
//! rules (keys only to their own address, certificates trusted only once the
//! admin confirms them) are in [`crate::connections`].

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::connections::{
    AppConnection, Checked, ConnectionForm, ConnectionRefused, OTHER, shown_fingerprint,
};
use crate::web::confirm::Confirmed;
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_BOARD_APPS, ADMIN_CONNECTIONS, ADMIN_CONNECTIONS_CHECK, ADMIN_CONNECTIONS_EDIT,
    ADMIN_CONNECTIONS_FOUND, ADMIN_CONNECTIONS_REMOVE, ADMIN_CONNECTIONS_SAVE, ADMIN_INTEGRATIONS,
    answer, button_with_value, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    CheckboxField, InputKind, NoticeKind, PageHead, Problem, TextField, Ui, checkbox_field,
    hidden_field, linked, notice, page, page_head, problem_list, screen_reader_context,
    submit_button, tabs, text_field,
};
use crate::web::{Context, Posted, now};

/// The tabs of Settings → Apps. "On dashboards" is one site's at a time, so
/// it keeps an address of its own (see [`crate::web::site_scope`]).
pub(crate) fn apps_tabs(ui: &Ui, current: &str) -> Markup {
    tabs(
        ui,
        Text::AppsTabsLabel,
        &[
            (ADMIN_CONNECTIONS, Text::AppsTabConnected),
            (ADMIN_CONNECTIONS_FOUND, Text::AppsTabFound),
            (ADMIN_BOARD_APPS, Text::AppsTabDashboards),
            (ADMIN_INTEGRATIONS, Text::AppsTabBuiltIn),
        ],
        current,
    )
}

/// The kinds on offer: the integrations available and on, then "Other".
fn kinds(ui: &Ui, apps: &[(String, String)]) -> Vec<(String, String)> {
    let mut kinds: Vec<(String, String)> = apps.to_vec();
    kinds.retain(|(key, _)| key != crate::connections::OTHER);
    kinds.push((
        OTHER.to_string(),
        ui.t(Text::ConnectionKindOther).into_owned(),
    ));
    kinds
}

fn kind_name(ui: &Ui, apps: &[(String, String)], kind: &str) -> String {
    kinds(ui, apps)
        .into_iter()
        .find(|(key, _)| key == kind)
        .map(|(_, name)| name)
        .unwrap_or_default()
}

/// What the form showed last, to show again beside a problem.
struct Shown<'a> {
    id: Option<i64>,
    form: &'a ConnectionForm,
    /// A certificate waiting for the admin to confirm (hex).
    confirm: Option<&'a str>,
    /// Apps were spotted on the hosts that aren't connected yet.
    waiting: bool,
}

/// `GET /admin/connections`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("added") => Some((NoticeKind::Done, Text::ConnectionAdded)),
        Some("saved") => Some((NoticeKind::Done, Text::ConnectionSaved)),
        Some("removed") => Some((NoticeKind::Done, Text::ConnectionRemoved)),
        _ => None,
    };
    let empty = prefilled(&context.query);
    let owner = crate::web::pages::common::is_owner(&context, who.account_id()).await;
    let (finding, any_machine) = match context
        .state
        .db
        .read(move |db| crate::connections::find::from_database(db, !owner))
        .await
    {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    if context.query.get("tab") == Some("found") {
        let ui = Ui::current();
        let main = html! {
            (page_head(&ui, &ui.t(Text::AppsTitle), PageHead::lead(ui.t(Text::FoundIntro)).id("found-heading")))
            (apps_tabs(&ui, ADMIN_CONNECTIONS_FOUND))
            (found_section(&ui, &finding, any_machine))
        };
        return page(&ui, Text::AppsTitle, false, main);
    }
    render(
        &context,
        message.map(|(kind, text)| (kind, text, None)),
        &[],
        &Shown {
            id: None,
            form: &empty,
            confirm: None,
            waiting: finding
                .apps
                .iter()
                .any(|found| found.sure && !found.recognise_only),
        },
    )
    .await
}

/// A new connection filled in from the network page's "Add it as an app"
/// (#74): a kind (only one the service check suggests), an address built here from an IP address and a port, and a
/// name. Anything else is left empty; saving checks everything again.
fn prefilled(query: &crate::web::form::FormAnswers) -> ConnectionForm {
    let kind = query
        .get("kind")
        .filter(|kind| crate::network::ports::is_app_kind(kind))
        .unwrap_or_default()
        .to_string();
    let host = query
        .get("host")
        .map(|host| host.trim_start_matches('[').trim_end_matches(']'))
        .and_then(|host| host.parse::<std::net::IpAddr>().ok());
    let port = query
        .get("port")
        .and_then(|port| port.parse::<u16>().ok())
        .filter(|port| *port > 0);
    // From a found app: an address typed out in full. Saving checks it as it
    // checks one typed by hand.
    let given = query
        .get("address")
        .filter(|address| {
            address.len() <= 300
                && (address.starts_with("http://") || address.starts_with("https://"))
                && !address.chars().any(|c| c.is_control() || c.is_whitespace())
        })
        .map(str::to_string);
    let address = match (host, port) {
        _ if given.is_some() => given.unwrap_or_default(),
        (Some(std::net::IpAddr::V4(ip)), Some(port)) => {
            ["http://", &ip.to_string(), ":", &port.to_string()].concat()
        }
        (Some(std::net::IpAddr::V6(ip)), Some(port)) => {
            ["http://[", &ip.to_string(), "]:", &port.to_string()].concat()
        }
        _ => String::new(),
    };
    let name = query
        .get("name")
        .filter(|name| {
            name.chars().count() <= crate::connections::MAX_NAME_CHARS
                && !name.chars().any(char::is_control)
        })
        .unwrap_or_default()
        .to_string();
    ConnectionForm {
        name,
        kind,
        address,
        ..ConnectionForm::default()
    }
}

async fn render(
    context: &Context,
    message: Option<(NoticeKind, Text, Option<String>)>,
    problems: &[Problem],
    shown: &Shown<'_>,
) -> Response {
    let ui = Ui::current();
    let list = match context.state.connections().list().await {
        Err(error) => return server_error(error),
        Ok(list) => list,
    };
    let editing = shown.id.and_then(|id| list.iter().find(|c| c.id == id));
    let (apps, makers): (Vec<(String, String)>, Vec<String>) =
        match crate::integrations::registry::list(&context.state.db).await {
            Err(error) => return server_error(error),
            Ok(found) => {
                let on: Vec<_> = found.into_iter().filter(|item| item.on).collect();
                (
                    on.iter()
                        .map(|item| (item.integration.key.clone(), item.integration.name.clone()))
                        .collect(),
                    on.iter()
                        .filter(|item| item.integration.accounts.is_some())
                        .map(|item| item.integration.key.clone())
                        .collect(),
                )
            }
        };
    let form_heading = match editing {
        Some(editing) => format!(
            "{}{}{}",
            ui.t(Text::ConnectionEditHeading),
            ' ',
            editing.name
        ),
        None => ui.t(Text::ConnectionAddHeading).into_owned(),
    };
    let main = html! {
        (problem_list(&ui, problems))
        (page_head(&ui, &ui.t(Text::AppsTitle), PageHead::lead(ui.t(Text::ConnectionsIntro)).more(ui.t(Text::ConnectionsIntroMore)).id("connections-heading")))
        (apps_tabs(&ui, ADMIN_CONNECTIONS))
        @if let Some((kind, text, detail)) = &message {
            (notice(&ui, *kind, *text))
            @if let Some(detail) = detail {
                p { code { (detail) } }
            }
        }
        @if shown.waiting {
            p { (linked(&ui, Text::FoundWaiting, ADMIN_CONNECTIONS_FOUND)) }
        }
        @if list.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::ConnectionsNone, Text::ConnectionsNoneHow, Some("#connection-form")))
        } @else {
            (table_box("connections-heading", html! {
                table.users.slim.connections {
                    thead { tr {
                        th scope="col" { (ui.t(Text::ConnectionNameLabel)) }
                        th scope="col" { (ui.t(Text::ConnectionKindLabel)) }
                        th scope="col" { (ui.t(Text::ConnectionAddressLabel)) }
                        th scope="col" { (ui.t(Text::ConnectionKeyColumn)) }
                        th scope="col" { (ui.t(Text::ConnectionTilesColumn)) }
                        th scope="col" { (ui.t(Text::ColumnActions)) }
                    } }
                    tbody {
                        @for connection in &list {
                            (row(&ui, &apps, &makers, connection))
                            // The form opens under the row it changes.
                            @if shown.id == Some(connection.id) {
                                tr.form-row {
                                    td colspan="6" {
                                        h2 #connection-form { (form_heading) }
                                        (form(&ui, &apps, shown, editing, problems))
                                    }
                                }
                            }
                        }
                    }
                }
            }))
        }
        @if editing.is_none() {
            (crate::web::ui::section_titled("connection-form", &form_heading, None, form(&ui, &apps, shown, editing, problems)))
        }
    };
    page(&ui, Text::AppsTitle, !problems.is_empty(), main)
}

/// The address that opens the Add form filled in from a found app: only the
/// kind, the machine's address and the app's name travel; adding still goes
/// through the form's own checks, "Confirm it's you" and two-factor.
fn add_link(found: &crate::connections::find::Found) -> String {
    crate::connections::find::add_link(ADMIN_CONNECTIONS, found)
}

fn found_section(
    ui: &Ui,
    finding: &crate::connections::find::Finding,
    any_machine: bool,
) -> Markup {
    use crate::web::pages::common::{ADMIN_FOUND_HIDE, ADMIN_FOUND_UNHIDE};
    let hidden_form =
        |action: &'static str, found: &crate::connections::find::Found, label: Text| {
            html! {
                form.inline-form method="post" action=(action) {
                    (hidden_field("machine", &found.machine))
                    (hidden_field("kind", &found.kind))
                    (hidden_field("host_port", &found.host_port))
                    button.button.button-secondary type="submit" {
                        (ui.t(label))
                        (screen_reader_context(ui, Text::ForName, &found.name))
                    }
                }
            }
        };
    // What an image name proves first; what only a port hints at is folded.
    let (sure, guesses): (Vec<_>, Vec<_>) = finding.apps.iter().partition(|found| found.sure);
    let table = |apps: &[&crate::connections::find::Found]| {
        html! {
            (table_box("found-heading", html! {
                table.slim {
                    thead { tr {
                        th scope="col" { (ui.t(Text::FoundColumnApp)) }
                        th scope="col" { (ui.t(Text::FoundColumnMachine)) }
                        th scope="col" { (ui.t(Text::FoundColumnAddress)) }
                        th scope="col" { (ui.t(Text::ColumnActions)) }
                    } }
                    tbody {
                        @for found in apps {
                            tr {
                                th scope="row" title=[found.image.as_deref()] {
                                    @if !found.sure { (ui.t(Text::FoundMightBe)) (' ') }
                                    (found.name)
                                    span.visually-hidden { (' ') (ui.t(Text::FoundImage)) (' ') (found.image.as_deref().unwrap_or_default()) }
                                    @if found.recognise_only {
                                        (' ') small { (ui.t(Text::FoundRecogniseOnly)) }
                                    }
                                }
                                td { (found.machine_name) }
                                td.cell-wrap {
                                    @if let Some(address) = &found.address {
                                        code { (address) }
                                    } @else {
                                        (ui.t(Text::FoundNoAddress))
                                    }
                                    @if found.local_only {
                                        br;
                                        small.hint { (ui.t(Text::FoundLocalOnly)) }
                                    }
                                }
                                td.users-actions {
                                    @if found.recognise_only {
                                    } @else if found.sure && !found.needs_key && found.address.is_some() {
                                        form.inline-form method="post" action=(ADMIN_CONNECTIONS) {
                                            (hidden_field("name", &found.name))
                                            (hidden_field("kind", &found.kind))
                                            (hidden_field("address", found.address.as_deref().unwrap_or_default()))
                                            button.button.button-secondary type="submit" {
                                                (ui.t(Text::FoundAddNow))
                                                (screen_reader_context(ui, Text::ForName, &found.name))
                                            }
                                        }
                                    } @else {
                                        a.button.button-secondary href=(add_link(found)) {
                                            (ui.t(Text::FoundAdd))
                                            (screen_reader_context(ui, Text::ForName, &found.name))
                                        }
                                    }
                                    (' ')
                                    (hidden_form(ADMIN_FOUND_HIDE, found, Text::FoundHide))
                                }
                            }
                        }
                    }
                }
            }))
        }
    };
    html! {
        div.found-apps {
            form.inline-form method="get" action=(ADMIN_CONNECTIONS) {
                (hidden_field("tab", "found"))
                button.button.button-secondary type="submit" { (ui.t(Text::FoundScan)) }
                (' ')
                span.hint {
                    @if let Some(at) = finding.last_looked {
                        (ui.t_with(Text::FoundLooked, &crate::web::pages::machines_shared::shown_time(Some(at))))
                    } @else {
                        (ui.t(Text::FoundNeverLooked))
                    }
                }
            }
            @if !any_machine {
                p { (ui.t(Text::FoundNoMachines)) }
            } @else if finding.apps.is_empty() {
                p { (ui.t(Text::FoundNone)) }
            }
            @if !sure.is_empty() {
                (table(&sure))
            }
            @if !guesses.is_empty() {
                details.card {
                    summary { (ui.t_with(Text::FoundGuesses, &guesses.len().to_string())) }
                    (table(&guesses))
                }
            }
            @if !finding.hidden.is_empty() {
                details.found-hidden {
                    summary { (ui.t(Text::FoundHiddenCount { count: i64::try_from(finding.hidden.len()).unwrap_or(0) })) }
                    ul {
                        @for found in &finding.hidden {
                            li {
                                (found.name) (' ') (ui.t_with(Text::FoundOn, &found.machine_name)) (' ')
                                (hidden_form(ADMIN_FOUND_UNHIDE, found, Text::FoundShowHidden))
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `POST /admin/connections/hide` and `/unhide`: only changes what is
/// offered. A machine that doesn't exist changes nothing.
async fn set_hidden(who: AdminSession, posted: Posted, hide: bool) -> Response {
    let Posted { context, answers } = posted;
    let (machine, kind, host_port) = (
        answer(&answers, "machine").to_string(),
        answer(&answers, "kind").to_string(),
        answer(&answers, "host_port").to_string(),
    );
    let owner = crate::web::pages::common::is_owner(&context, who.account_id()).await;
    if kind.len() > 60 || host_port.len() > 300 || machine.len() > 100 {
        return redirect(ADMIN_CONNECTIONS);
    }
    let result = context
        .state
        .db
        .call(move |db| {
            // A Co-Admin can't change what is offered from the Admin's own machines.
            if !owner && crate::machines::made_by_owner(db, &machine)? == Some(true) {
                return Ok(());
            }
            crate::connections::find::set_hidden(db, &machine, &kind, &host_port, hide)?;
            Ok(())
        })
        .await;
    match result {
        Ok(()) => redirect(ADMIN_CONNECTIONS_FOUND),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}

pub async fn hide(who: AdminSession, posted: Posted) -> Response {
    set_hidden(who, posted, true).await
}

pub async fn unhide(who: AdminSession, posted: Posted) -> Response {
    set_hidden(who, posted, false).await
}

fn row(
    ui: &Ui,
    apps: &[(String, String)],
    makers: &[String],
    connection: &AppConnection,
) -> Markup {
    let id = connection.id.to_string();
    html! {
        tr {
            th scope="row" { (connection.name) }
            td { (kind_name(ui, apps, &connection.kind)) }
            td {
                code { (connection.address) }
                @if makers.contains(&connection.kind)
                    && crate::connections::plain_http_exposed(&connection.address)
                {
                    br; small.hint { (ui.t(Text::ConnectionPlainHttpWarning)) }
                }
                @if let Some(certificate) = &connection.certificate {
                    br; small { (ui.t(Text::ConnectionOwnCertificateShort)) (' ') code { (shown_fingerprint(certificate)) } }
                }
            }
            td { (ui.t(if connection.has_secret { Text::ConnectionKeySaved } else { Text::NoneShort })) }
            td { (connection.tiles) }
            td.users-actions {
                a.button.button-secondary href=([ADMIN_CONNECTIONS_EDIT, "?id=", &id, "#connection-form"].concat()) {
                    (ui.t(Text::ConnectionEditLink))
                    (screen_reader_context(ui, Text::ForName, &connection.name))
                }
                (' ')
                (button_with_value(ui, ADMIN_CONNECTIONS_CHECK, "id", &id, Text::ConnectionCheckButton, Some((Text::ForName, &connection.name))))
                (' ')
                details.users-menu name="users-menu" {
                    summary title=(ui.t(Text::UsersMenuLabel)) {
                        span aria-hidden="true" { (crate::web::pages::admin_users::MENU_DOTS) }
                        span.visually-hidden { (ui.t(Text::UsersMenuLabel)) (screen_reader_context(ui, Text::ForName, &connection.name)) }
                    }
                    ul {
                        li {
                            form method="post" action=(ADMIN_CONNECTIONS_REMOVE) {
                                (hidden_field("id", &id))
                                button.users-delete type="submit" {
                                    (ui.t(Text::ConnectionRemoveButton))
                                    (screen_reader_context(ui, Text::ForName, &connection.name))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn form(
    ui: &Ui,
    apps: &[(String, String)],
    shown: &Shown<'_>,
    editing: Option<&AppConnection>,
    problems: &[Problem],
) -> Markup {
    let problem = |field: &str| problems.iter().find(|p| p.field == field).map(|p| p.text);
    let action = if shown.id.is_some() {
        ADMIN_CONNECTIONS_SAVE
    } else {
        ADMIN_CONNECTIONS
    };
    // A new connection starts on "Choose an app", not on whichever app
    // sorts first (design review 2026-11-23, #201); sending it unchosen is
    // refused as an unknown kind.
    let chosen = shown.form.kind.as_str();
    html! {
        form method="post" action=(action) novalidate {
            @if let Some(id) = shown.id {
                (hidden_field("id", &id.to_string()))
            }
            div.field.field-has-problem[problem("kind").is_some()] {
                label.label for="kind" { (ui.t(Text::ConnectionKindLabel)) }
                @if let Some(text) = problem("kind") {
                    (crate::web::ui::field_problem(ui, Some("kind-problem"), text))
                }
                select.text-input #kind name="kind"
                    aria-describedby=[problem("kind").map(|_| "kind-problem")]
                    aria-invalid=[problem("kind").map(|_| "true")] {
                    // The current kind is always offered, even switched off or
                    // gone, so saving never changes it unseen (review).
                    @if !shown.form.kind.is_empty()
                        && !kinds(ui, apps).iter().any(|(key, _)| *key == shown.form.kind)
                    {
                        option value=(shown.form.kind) selected {
                            (shown.form.kind) (' ') (ui.t(Text::IntegrationUnavailableOption))
                        }
                    }
                    @if chosen.is_empty() {
                        option value="" selected { (ui.t(Text::ConnectionChooseApp)) }
                    }
                    @for (key, name) in kinds(ui, apps) {
                        option value=(key) selected[key == chosen] { (name) }
                    }
                }
            }
            (text_field(ui, &TextField {
                name: "name",
                label: Text::ConnectionNameLabel,
                hint: Some(Text::ConnectionNameHint),
                value: &shown.form.name,
                problem: problem("name"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (text_field(ui, &TextField {
                name: "address",
                label: Text::ConnectionAddressLabel,
                hint: Some(Text::ConnectionAddressHint),
                value: &shown.form.address,
                problem: problem("address"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (text_field(ui, &TextField {
                name: "secret",
                label: Text::ConnectionSecretLabel,
                hint: Some(if editing.is_some_and(|c| c.has_secret) {
                    Text::ConnectionSecretKeepHint
                } else {
                    Text::ConnectionSecretHint
                }),
                value: "",
                problem: problem("secret"),
                autocomplete: "off",
                input: InputKind::secret(editing.is_some_and(|c| c.has_secret)),
            }))
            (text_field(ui, &TextField {
                name: "account_domain",
                label: Text::ConnectionAccountDomainLabel,
                hint: Some(Text::ConnectionAccountDomainHint),
                value: &shown.form.account_domain,
                problem: problem("account_domain"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (checkbox_field(ui, &CheckboxField {
                name: "own_certificate",
                label: Text::ConnectionOwnCertificateLabel,
                hint: Some(Text::ConnectionOwnCertificateHint),
                checked: shown.form.own_certificate,
            }))
            // 2026-11-18: the admin confirms the certificate is the
            // app's before Bottleship trusts it.
            @if let Some(confirm) = shown.confirm {
                section.notice.notice-important aria-labelledby="certificate-heading" {
                    h3 #certificate-heading { (ui.t(Text::ConnectionConfirmCertificateHeading)) }
                    p { (ui.t(Text::ConnectionConfirmCertificateIntro)) }
                    p { code.fingerprint { (crate::connections::shown_fingerprint(&hex_bytes(confirm))) } }
                    (hidden_field("confirmed_certificate", confirm))
                    div.choice {
                        input type="checkbox" id="certificate_is_mine" name="certificate_is_mine" value="1";
                        label for="certificate_is_mine" { (ui.t(Text::ConnectionCertificateIsMine)) }
                    }
                }
            }
            (submit_button(ui, if shown.id.is_some() { Text::ConnectionSaveButton } else { Text::ConnectionAddButton }))
        }
        @if shown.id.is_some() {
            p { a href=(ADMIN_CONNECTIONS) { (ui.t(Text::CancelLink)) } }
        }
    }
}

fn hex_bytes(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .filter_map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

fn form_from(answers: &crate::web::form::FormAnswers) -> ConnectionForm {
    let confirmed = (answer(answers, "certificate_is_mine") == "1")
        .then(|| answer(answers, "confirmed_certificate").to_string())
        .filter(|hex| !hex.is_empty());
    ConnectionForm {
        name: answer(answers, "name").to_string(),
        kind: answer(answers, "kind").to_string(),
        address: answer(answers, "address").to_string(),
        secret: answer(answers, "secret").to_string(),
        own_certificate: answer(answers, "own_certificate") == "1",
        confirmed_certificate: confirmed,
        account_domain: answer(answers, "account_domain")
            .trim()
            .to_ascii_lowercase(),
    }
}

/// A refusal as a problem on a field, or a certificate to confirm.
fn refused(refusal: &ConnectionRefused) -> (Option<Problem>, Option<String>) {
    let problem = |field: &'static str, text: Text| (Some(Problem { field, text }), None);
    match refusal {
        ConnectionRefused::Name => problem("name", Text::ConnectionNameRefused),
        ConnectionRefused::NameTaken => problem("name", Text::ConnectionNameTaken),
        ConnectionRefused::Kind => problem("kind", Text::ConnectionKindRefused),
        ConnectionRefused::KindInUse => problem("kind", Text::ConnectionKindInUse),
        ConnectionRefused::Address => problem("address", Text::ConnectionAddressRefused),
        ConnectionRefused::AddressCharacter(character) => problem(
            "address",
            Text::AddressCharacterRefused {
                character: *character,
            },
        ),
        ConnectionRefused::AddressForbidden => problem("address", Text::TileFetchFromForbidden),
        ConnectionRefused::Secret => problem("secret", Text::ConnectionSecretRefused),
        ConnectionRefused::AccountDomain => {
            problem("account_domain", Text::ConnectionAccountDomainRefused)
        }
        ConnectionRefused::SecretNeededAgain => problem("secret", Text::ConnectionSecretAgain),
        ConnectionRefused::CertificateNeedsHttps => {
            problem("address", Text::ConnectionCertificateNeedsHttps)
        }
        ConnectionRefused::CertificateUnreachable(_) => {
            problem("address", Text::ConnectionCertificateUnreachable)
        }
        ConnectionRefused::ConfirmCertificate(hex) => (None, Some(hex.clone())),
        ConnectionRefused::CertificateDiffers(hex) => (
            Some(Problem {
                field: "address",
                text: Text::ConnectionCertificateDiffers,
            }),
            Some(hex.clone()),
        ),
    }
}

async fn answer_refusal(
    context: &Context,
    id: Option<i64>,
    form: &ConnectionForm,
    refusal: &ConnectionRefused,
) -> Response {
    let (problem, confirm) = refused(refusal);
    let problems: Vec<Problem> = problem.into_iter().collect();
    let message = match refusal {
        ConnectionRefused::CertificateUnreachable(detail) => Some((
            NoticeKind::Important,
            Text::ConnectionCertificateUnreachable,
            Some(detail.clone()),
        )),
        _ => None,
    };
    render(
        context,
        message,
        &problems,
        &Shown {
            id,
            form,
            confirm: confirm.as_deref(),
            waiting: false,
        },
    )
    .await
}

/// `POST /admin/connections`: add one.
pub async fn add(who: crate::auth::TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let form = form_from(&answers);
    match context
        .state
        .connections()
        .add(&who, &form, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(_)) => {
            let name = form.name.trim().to_string();
            crate::web::pages::common::tell_admin_after(
                &context,
                who.account_id(),
                move |co_admin| {
                    crate::auth::co_admin::said::connection(
                        co_admin,
                        crate::auth::co_admin::said::Connection::Added,
                        &name,
                    )
                },
            )
            .await;
            redirect(&[ADMIN_CONNECTIONS, "?notice=added"].concat())
        }
        Ok(Err(refusal)) => answer_refusal(&context, None, &form, &refusal).await,
    }
}

/// `GET /admin/connections/edit?id=`.
pub async fn edit(_who: crate::auth::TwoStepAdminSession, context: Context) -> Response {
    let id: Option<i64> = context.query.get("id").and_then(|id| id.parse().ok());
    let found = match id {
        None => None,
        Some(id) => match context.state.connections().get(id).await {
            Err(error) => return server_error(error),
            Ok(found) => found,
        },
    };
    let Some(found) = found else {
        return redirect(ADMIN_CONNECTIONS);
    };
    let form = ConnectionForm {
        name: found.name.clone(),
        kind: found.kind.clone(),
        address: found.address.clone(),
        secret: String::new(),
        own_certificate: found.certificate.is_some(),
        confirmed_certificate: None,
        account_domain: found.account_domain.clone().unwrap_or_default(),
    };
    render(
        &context,
        None,
        &[],
        &Shown {
            id: Some(found.id),
            form: &form,
            confirm: None,
            waiting: false,
        },
    )
    .await
}

/// `POST /admin/connections/save`.
pub async fn save(who: crate::auth::TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = answer(&answers, "id").parse::<i64>().ok() else {
        return redirect(ADMIN_CONNECTIONS);
    };
    let mut form = form_from(&answers);
    // Unchanged trust in the same certificate needs no new confirmation.
    if form.own_certificate
        && form.confirmed_certificate.is_none()
        && let Ok(Some(saved)) = context.state.connections().get(id).await
        && let Some(certificate) = saved.certificate
        && saved.address == form.address.trim().trim_end_matches('/')
    {
        form.confirmed_certificate = Some(crate::auth::hex(&certificate));
    }
    match context
        .state
        .connections()
        .save(&who, id, &form, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(())) => {
            // It may be the Admin's own (#212).
            let name = form.name.trim().to_string();
            crate::web::pages::common::tell_admin_after(
                &context,
                who.account_id(),
                move |co_admin| {
                    crate::auth::co_admin::said::connection(
                        co_admin,
                        crate::auth::co_admin::said::Connection::Changed,
                        &name,
                    )
                },
            )
            .await;
            redirect(&[ADMIN_CONNECTIONS, "?notice=saved"].concat())
        }
        Ok(Err(refusal)) => answer_refusal(&context, Some(id), &form, &refusal).await,
    }
}

/// `POST /admin/connections/remove`.
pub async fn remove(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = answer(&answers, "id").parse::<i64>().ok() else {
        return redirect(ADMIN_CONNECTIONS);
    };
    let found = match context.state.connections().get(id).await {
        Err(error) => return server_error(error),
        Ok(found) => found,
    };
    let Some(found) = found else {
        return redirect(ADMIN_CONNECTIONS);
    };
    // Tiles read through it: say so first, and ask.
    if found.tiles > 0 && answer(&answers, "tiles_ok") != "1" {
        let ui = Ui::current();
        let main = html! {
            h1 { (ui.t(Text::ConnectionRemoveTitle)) (' ') (found.name) }
            p { (ui.t_with(Text::ConnectionRemoveTiles, &found.tiles.to_string())) }
            form method="post" action=(ADMIN_CONNECTIONS_REMOVE) {
                (hidden_field("id", &id.to_string()))
                (hidden_field("tiles_ok", "1"))
                (crate::web::ui::danger_button(&ui, Text::ConnectionRemoveButton))
            }
            p { a href=(ADMIN_CONNECTIONS) { (ui.t(Text::CancelLink)) } }
        };
        return page(&ui, Text::ConnectionRemoveTitle, false, main);
    }
    match context
        .state
        .connections()
        .remove(&who, id, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => {
            let name = found.name.clone();
            crate::web::pages::common::tell_admin_after(
                &context,
                who.account_id(),
                move |co_admin| {
                    crate::auth::co_admin::said::connection(
                        co_admin,
                        crate::auth::co_admin::said::Connection::Removed,
                        &name,
                    )
                },
            )
            .await;
            redirect(&[ADMIN_CONNECTIONS, "?notice=removed"].concat())
        }
    }
}

/// `POST /admin/connections/check`: ask the app once.
pub async fn check(_who: crate::auth::TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = answer(&answers, "id").parse::<i64>().ok() else {
        return redirect(ADMIN_CONNECTIONS);
    };
    let checked = match context.state.connections().check(id, now()).await {
        Err(error) => return server_error(error),
        Ok(checked) => checked,
    };
    let message = match checked {
        None => return redirect(ADMIN_CONNECTIONS),
        Some(Checked::Works) => (NoticeKind::Done, Text::ConnectionWorks, None),
        Some(Checked::Answered(status)) => (
            NoticeKind::Done,
            Text::ConnectionAnswered,
            Some(status.to_string()),
        ),
        Some(Checked::Problem(problem)) => (
            NoticeKind::Important,
            problem.text(),
            problem.detail().map(str::to_string),
        ),
    };
    let empty = ConnectionForm::default();
    render(
        &context,
        Some(message),
        &[],
        &Shown {
            id: None,
            form: &empty,
            confirm: None,
            waiting: false,
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use crate::web::form::FormAnswers;

    #[test]
    fn a_connection_is_filled_in_only_with_checked_values() {
        let form = prefilled(&FormAnswers::parse(
            "kind=jellyfin&host=192.168.1.5&port=8096&name=den-pi",
        ));
        assert_eq!(form.kind, "jellyfin");
        assert_eq!(form.address, "http://192.168.1.5:8096");
        assert_eq!(form.name, "den-pi");
        assert!(form.secret.is_empty());
        let six = prefilled(&FormAnswers::parse(
            "kind=plex&host=%5bfd00%3a%3a5%5d&port=32400",
        ));
        assert_eq!(six.address, "http://[fd00::5]:32400");
        // A kind the service check doesn't suggest, a host that isn't an
        // address, or a missing port: left empty.
        let bad = prefilled(&FormAnswers::parse(
            "kind=other&host=evil.example&port=8096&name=a%0ab",
        ));
        assert!(bad.kind.is_empty() && bad.address.is_empty() && bad.name.is_empty());
        assert!(
            prefilled(&FormAnswers::parse("host=192.168.1.5"))
                .address
                .is_empty()
        );
    }
}
