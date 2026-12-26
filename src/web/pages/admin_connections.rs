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
    ADMIN_CONNECTIONS_FOUND, ADMIN_CONNECTIONS_REMOVE, ADMIN_CONNECTIONS_SAVE,
    ADMIN_CONNECTIONS_TEST, ADMIN_DASHBOARDS, ADMIN_INTEGRATIONS, DASHBOARD, answer,
    button_with_value, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    CheckboxField, InputKind, NoticeKind, PageHead, Problem, TextField, Ui, checkbox_field,
    hidden_field, linked, notice, notice_and, page, page_head, problem_list, screen_reader_context,
    submit_button, tabs, text_field, text_field_hinted,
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
    /// The form was opened from this found app.
    found: Option<&'a crate::connections::find::Found>,
    /// Said with the message after adding an app that no dashboard shows yet.
    next: Option<Markup>,
}

/// After adding an app: that it isn't on a dashboard yet, and a way to put
/// it on one (#597). The button opens that dashboard's editor with the app
/// chosen in its add panel; nothing is added until the admin picks there.
/// `None` when nothing reads such an app, or some item shows it already.
async fn not_shown_yet(
    who: &AdminSession,
    context: &Context,
) -> Result<Option<Markup>, crate::auth::AuthError> {
    let Some(id) = context
        .query
        .get("new")
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return Ok(None);
    };
    let list = context.state.connections().list().await?;
    let Some(new) = list.iter().find(|one| one.id == id && one.tiles == 0) else {
        return Ok(None);
    };
    let read = crate::integrations::registry::list(&context.state.db)
        .await?
        .iter()
        .any(|item| item.on && item.integration.key == new.kind);
    if !read {
        return Ok(None);
    }
    let boards = context.state.dashboards().all(who).await?;
    let ui = Ui::current();
    Ok(Some(html! {
        div.notice-next {
            p { strong { (ui.t(Text::ConnectionNotShown)) } (' ') (ui.t(Text::ConnectionNotShownHow)) }
            @if boards.is_empty() {
                p { (linked(&ui, Text::ConnectionNoDashboard, ADMIN_DASHBOARDS)) }
            } @else {
                form method="get" action=(DASHBOARD) {
                    (hidden_field("edit", "1"))
                    (hidden_field("add", &new.kind))
                    (hidden_field("connection", &new.id.to_string()))
                    div.field {
                        label.label for="show-on" { (ui.t(Text::ConnectionShowOnLabel)) }
                        select.text-input #show-on name="id" {
                            @for board in &boards {
                                option value=(board.id.get()) { (board.name) }
                            }
                        }
                    }
                    button.button type="submit" { (ui.t(Text::ConnectionShowButton)) }
                    a href=(ADMIN_CONNECTIONS) { (ui.t(Text::ConnectionShowLater)) }
                }
            }
        }
    }))
}

/// `GET /admin/connections`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("added") => Some((NoticeKind::Done, Text::ConnectionAdded, None)),
        Some("added_reached") => Some((NoticeKind::Done, Text::ConnectionAddedReached, None)),
        Some("added_unreached") => {
            let problem = why_problem(context.query.get("why").unwrap_or_default());
            Some((
                NoticeKind::Important,
                Text::ConnectionAddedUnreached,
                Some(Ui::current().t(problem.text()).to_string()),
            ))
        }
        Some("saved") => Some((NoticeKind::Done, Text::ConnectionSaved, None)),
        Some("removed") => Some((NoticeKind::Done, Text::ConnectionRemoved, None)),
        _ => None,
    };
    let next = if context
        .query
        .get("notice")
        .is_some_and(|notice| notice.starts_with("added"))
    {
        match not_shown_yet(&who, &context).await {
            Err(error) => return server_error(error),
            Ok(next) => next,
        }
    } else {
        None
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
            // Only a notice: any admin may hide a found app.
            @if !crate::web::pages::common::two_step(&context) {
                (crate::web::ui::two_factor_gate(&ui, Text::ConnectionsNeedTwoStep))
            }
            (found_section(&ui, &finding, any_machine))
        };
        return page(&ui, Text::AppsTitle, false, main);
    }
    // Opened from a found app: the form says where that app runs and where
    // its key is, from what is stored (never from the link).
    let from_found = finding.apps.iter().find(|found| {
        found.address.as_deref() == Some(empty.address.as_str())
            && (!found.others.is_empty() || found.kind == empty.kind)
    });
    render(
        &context,
        message,
        &[],
        &Shown {
            id: None,
            form: &empty,
            confirm: None,
            waiting: finding
                .apps
                .iter()
                .any(|found| found.sure && !found.recognise_only),
            found: from_found,
            next,
        },
    )
    .await
}

/// A new connection filled in from a found app (#522) or the network page's
/// "Add it as an app" (#74): a built-in app's kind, a typed-out address or
/// one built here from an IP address and a port, and a name. Anything else is
/// left empty; saving checks everything again.
fn prefilled(query: &crate::web::form::FormAnswers) -> ConnectionForm {
    let kind = query
        .get("kind")
        .filter(|kind| {
            crate::integrations::BUILT_IN
                .iter()
                .any(|(key, _)| key == kind)
        })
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
    let (apps, makers, about): (Vec<(String, String)>, Vec<String>, AboutApps) =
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
                    AboutApps {
                        boxes: on
                            .iter()
                            .filter_map(|item| {
                                let boxes = boxes_of(&ui, &item.integration)?;
                                Some((item.integration.key.clone(), boxes))
                            })
                            .collect(),
                        hints: on
                            .iter()
                            // A name-and-password app says it under its boxes.
                            .filter(|item| item.integration.name_and_password.is_none())
                            .filter_map(|item| {
                                let hint = &item.integration.find.as_ref()?.key_hint;
                                (!hint.is_empty())
                                    .then(|| (item.integration.key.clone(), hint.clone()))
                            })
                            .collect(),
                        domain: on
                            .iter()
                            .filter(|item| {
                                item.integration
                                    .accounts
                                    .as_ref()
                                    .is_some_and(crate::integrations::Accounts::uses_domain)
                            })
                            .map(|item| item.integration.key.clone())
                            .collect(),
                    },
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
    let can_change = crate::web::pages::common::two_step(context);
    let zones = match editing {
        Some(editing) => super::connection_zones::section(context, &ui, editing).await,
        None => html! {},
    };
    // The list at the top links to a box that shows: a name-and-password app's
    // key box is hidden, so its problems point to the name.
    let listed: Vec<Problem> = problems
        .iter()
        .map(|problem| Problem {
            field: if problem.field == "secret" && about.boxes.contains_key(&shown.form.kind) {
                "secret_name"
            } else {
                problem.field
            },
            text: problem.text,
        })
        .collect();
    let main = html! {
        (problem_list(&ui, &listed))
        (page_head(&ui, &ui.t(Text::AppsTitle), PageHead::lead(ui.t(Text::ConnectionsIntro)).more(ui.t(Text::ConnectionsIntroMore)).id("connections-heading")))
        (apps_tabs(&ui, ADMIN_CONNECTIONS))
        @if let Some((kind, text, detail)) = &message {
            @if let Some(next) = &shown.next {
                (notice_and(&ui, *kind, *text, html! {
                    @if let Some(detail) = detail { p { code { (detail) } } }
                    (next)
                }))
            } @else {
                (notice(&ui, *kind, *text))
                @if let Some(detail) = detail {
                    p { code { (detail) } }
                }
            }
        }
        @if !can_change {
            (crate::web::ui::two_factor_gate(&ui, Text::ConnectionsNeedTwoStep))
        }
        @if shown.waiting {
            p { (linked(&ui, Text::FoundWaiting, ADMIN_CONNECTIONS_FOUND)) }
        }
        @if list.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::ConnectionsNone, Text::ConnectionsNoneHow, Some("#connection-form")))
        } @else {
            (crate::web::ui::gated(&ui, can_change, table_box("connections-heading", html! {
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
                                        (form(&ui, &apps, &about, shown, editing, problems))
                                        (zones)
                                        (super::chat_signin::section(&ui, connection))
                                    }
                                }
                            }
                        }
                    }
                }
            })))
        }
        @if editing.is_none() {
            (crate::web::ui::gated(&ui, can_change, crate::web::ui::section_titled("connection-form", &form_heading, None, form(&ui, &apps, &about, shown, editing, problems))))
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

/// One app's name, or for a guess that several fit, "A, B or C".
fn app_names(ui: &Ui, found: &crate::connections::find::Found) -> String {
    let Some((last, before)) = found.others.split_last() else {
        return found.name.clone();
    };
    let mut names = found.name.clone();
    for name in before {
        names.push_str(&ui.t(Text::SocketListJoin));
        names.push_str(name);
    }
    names.push(' ');
    names.push_str(&ui.t(Text::FoundOr));
    names.push(' ');
    names.push_str(last);
    names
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
                        (screen_reader_context(ui, Text::ForName, &app_names(ui, found)))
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
                                th scope="row" {
                                    @if !found.sure { (ui.t(Text::FoundMightBe)) (' ') }
                                    (app_names(ui, found))
                                    @if found.recognise_only {
                                        (' ') small { (ui.t(Text::FoundRecogniseOnly)) }
                                    }
                                    @if let Some(image) = &found.image {
                                        small { (ui.t(Text::FoundImage)) (' ') (image) }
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
                                    } @else if found.sure && !found.needs_key && !found.local_only && found.address.is_some() {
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
                                            (screen_reader_context(ui, Text::ForName, &app_names(ui, found)))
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
                                (app_names(ui, found)) (' ') (ui.t_with(Text::FoundOn, &found.machine_name)) (' ')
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
                @if let Some(public) = &connection.public_address {
                    br; small { (ui.t(Text::ConnectionPublicAddressShort)) (' ') code { (public) } }
                }
            }
            td { (ui.t(if connection.has_secret { Text::ConnectionKeySaved } else { Text::NoneShort })) }
            td { (connection.tiles) }
            td.users-actions {
                a.button.button-secondary href=(connection_form_url(connection.id)) {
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

/// What the form says about each app, by its kind.
struct AboutApps {
    hints: KeyHints,
    /// The apps that sign in with a name and a password (#677).
    boxes: BoxesByKind,
    /// The apps that make accounts under a domain: only they show that box
    /// (#633).
    domain: Vec<String>,
}

/// Where each app keeps its key and how to type it, by its kind.
type KeyHints = std::collections::BTreeMap<String, String>;

/// The key's one box. Where the chosen app has words of its own for it, they
/// stand in place of the general hint, as the box's own hint (#676); the
/// page's script says it again when another app is chosen.
fn key_box(ui: &Ui, about: &AboutApps, chosen: &str, saved: bool, problem: Option<Text>) -> Markup {
    let own = about.hints.get(chosen).map(String::as_str);
    let usual = ui.t(Text::ConnectionSecretHint);
    let keep = saved.then(|| ui.t(Text::ConnectionSecretKeepHint));
    let hint = match (own, keep.as_deref()) {
        (Some(own), Some(keep)) => [own, keep].join(crate::imports::words::SPACE),
        (None, Some(keep)) => keep.to_string(),
        (own, None) => own.unwrap_or(&usual).to_string(),
    };
    html! {
        div data-key-box data-key-hints=(serde_json::json!(about.hints))
            data-usual=(usual) data-keep=[keep.as_deref()] {
            (text_field_hinted(ui, &TextField {
                name: "secret",
                label: Text::ConnectionSecretLabel,
                hint: None,
                value: "",
                // A name-and-password app says it at its own boxes.
                problem: problem.filter(|_| !about.boxes.contains_key(chosen)),
                autocomplete: "off",
                input: InputKind::secret(saved),
            }, Some(hint)))
        }
    }
}

/// A connection's own form, where its login is added or changed.
pub(super) fn connection_form_url(id: i64) -> String {
    let id = id.to_string();
    [ADMIN_CONNECTIONS_EDIT, "?id=", &id, "#connection-form"].concat()
}

/// What the two boxes of a name-and-password app say (#677).
#[derive(Debug, Clone, serde::Serialize)]
pub struct Boxes {
    name: String,
    password: String,
    hint: String,
}

/// The name-and-password apps' boxes, by their kind.
pub type BoxesByKind = std::collections::BTreeMap<String, Boxes>;

/// The app's two boxes, if it signs in with a name and a password.
pub(super) fn boxes_of(ui: &Ui, app: &crate::integrations::Integration) -> Option<Boxes> {
    let words = app.name_and_password.as_ref()?;
    let label =
        |own: &Option<String>, usual: Text| own.clone().unwrap_or_else(|| ui.t(usual).into_owned());
    Some(Boxes {
        name: label(&words.name_label, Text::ConnectionUserName),
        password: label(&words.password_label, Text::ConnectionPassword),
        hint: words.hint.clone(),
    })
}

/// The key as typed: a name and a password from their own boxes are joined
/// the way the app is sent them, `name:password`; with both empty it is the
/// key's one box.
pub(super) fn typed_secret(answers: &crate::web::form::FormAnswers) -> Result<String, Text> {
    let name = answer(answers, "secret_name").trim();
    let password = answer(answers, "secret_password");
    match (name.is_empty(), password.is_empty()) {
        (true, true) => Ok(answer(answers, "secret").to_string()),
        (false, false) if name.contains(':') => Err(Text::ConnectionNameColon),
        (false, false) => Ok([name, ":", password].concat()),
        _ => Err(Text::ConnectionBothNeeded),
    }
}

/// Where [`name_and_password_boxes`] stand and what they show.
pub(super) struct PairBoxes<'a> {
    pub boxes: &'a BoxesByKind,
    /// The app picked now.
    pub chosen: &'a str,
    /// The `id` of the list an app is picked from.
    pub from: &'a str,
    /// What the boxes' `id`s start with.
    pub prefix: &'a str,
    /// A key is saved already.
    pub saved: bool,
    pub problem: Option<Text>,
}

/// A name and a password, each in its own box, in place of the key's one box.
/// The page's script shows the pair or the key's box for the app picked;
/// without it both show.
pub(super) fn name_and_password_boxes(ui: &Ui, pair: &PairBoxes<'_>) -> Markup {
    if pair.boxes.is_empty() {
        return html! {};
    }
    let shown = pair.boxes.get(pair.chosen);
    let id = |part: &str| format!("{}secret_{part}", pair.prefix);
    let hint_id = id("name-hint");
    let problem_id = id("name-problem");
    let described_by = match pair.problem {
        Some(_) => [hint_id.as_str(), problem_id.as_str()].join(crate::imports::words::SPACE),
        None => hint_id.clone(),
    };
    let saved = pair.saved.then_some(crate::web::ui::SAVED_SECRET_SHOWN);
    html! {
        div data-boxes=(serde_json::json!(pair.boxes)) data-boxes-from=(pair.from) {
            div.field.field-has-problem[pair.problem.is_some()] {
                label.label for=(id("name")) {
                    @match shown {
                        Some(boxes) => (boxes.name),
                        None => (ui.t(Text::ConnectionUserName)),
                    }
                }
                p.hint id=(hint_id) {
                    span data-box-hint { (shown.map(|boxes| boxes.hint.as_str()).unwrap_or_default()) }
                    (' ')
                    @if pair.saved {
                        (ui.t(Text::ConnectionPairKeepHint))
                    } @else if shown.is_none() {
                        // Only read without the script, which hides the pair.
                        span data-no-script { (ui.t(Text::ConnectionPairUnsetHint)) }
                    }
                }
                @if let Some(problem) = pair.problem {
                    (crate::web::ui::field_problem(ui, Some(&problem_id), problem))
                }
                input.text-input type="text" id=(id("name")) name="secret_name" value=""
                    placeholder=[saved] autocomplete="off" autocapitalize="off" spellcheck="false"
                    aria-describedby=(described_by)
                    aria-invalid=[pair.problem.map(|_| "true")];
            }
            div.field {
                label.label for=(id("password")) {
                    @match shown {
                        Some(boxes) => (boxes.password),
                        None => (ui.t(Text::ConnectionPassword)),
                    }
                }
                // `new-password`: a browser doesn't put the admin's own
                // saved password in here.
                input.text-input type="password" id=(id("password")) name="secret_password" value=""
                    placeholder=[saved] autocomplete="new-password" autocapitalize="off" spellcheck="false";
            }
        }
    }
}

fn form(
    ui: &Ui,
    apps: &[(String, String)],
    about: &AboutApps,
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
            @if let Some(found) = shown.found {
                p.hint {
                    (ui.t_with(Text::FoundRunsOn, &found.machine_name)) (' ')
                    (ui.t(Text::FoundImage)) (' ') (found.image.as_deref().unwrap_or_default())
                }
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
            (key_box(ui, about, chosen, editing.is_some_and(|c| c.has_secret), problem("secret")))
            (name_and_password_boxes(ui, &PairBoxes {
                boxes: &about.boxes,
                chosen,
                from: "kind",
                prefix: "",
                saved: editing.is_some_and(|c| c.has_secret),
                problem: problem("secret").filter(|_| about.boxes.contains_key(chosen)),
            }))
            // Hidden by the page's script for an app that has no use for it;
            // one already filled in, or refused, always shows.
            div data-for-kinds=[(shown.form.account_domain.is_empty() && problem("account_domain").is_none())
                .then(|| serde_json::json!(about.domain))] {
            (text_field(ui, &TextField {
                name: "account_domain",
                label: Text::ConnectionAccountDomainLabel,
                hint: Some(Text::ConnectionAccountDomainHint),
                value: &shown.form.account_domain,
                problem: problem("account_domain"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            }
            details.setting-more open[!shown.form.public_address.is_empty()
                || shown.form.own_certificate
                || problem("public_address").is_some()] {
                summary { (ui.t(Text::ConnectionMoreOptions)) }
            (text_field(ui, &TextField {
                name: "public_address",
                label: Text::ConnectionPublicAddressLabel,
                hint: Some(Text::ConnectionPublicAddressHint),
                value: &shown.form.public_address,
                problem: problem("public_address"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (checkbox_field(ui, &CheckboxField {
                name: "own_certificate",
                label: Text::ConnectionOwnCertificateLabel,
                hint: Some(Text::ConnectionOwnCertificateHint),
                checked: shown.form.own_certificate,
            }))
            }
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
            (' ')
            button.button.button-secondary type="submit" formaction=(ADMIN_CONNECTIONS_TEST) { (ui.t(Text::ConnectionTestButton)) }
            p.hint { (ui.t(Text::ConnectionTestHint)) }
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

/// The form as typed, and what is wrong with the name and password if they
/// can't be joined.
fn form_from(answers: &crate::web::form::FormAnswers) -> (ConnectionForm, Option<Text>) {
    let (secret, wrong) = match typed_secret(answers) {
        Ok(secret) => (secret, None),
        Err(text) => (String::new(), Some(text)),
    };
    let confirmed = (answer(answers, "certificate_is_mine") == "1")
        .then(|| answer(answers, "confirmed_certificate").to_string())
        .filter(|hex| !hex.is_empty());
    let form = ConnectionForm {
        name: answer(answers, "name").to_string(),
        kind: answer(answers, "kind").to_string(),
        address: answer(answers, "address").to_string(),
        secret,
        own_certificate: answer(answers, "own_certificate") == "1",
        confirmed_certificate: confirmed,
        account_domain: answer(answers, "account_domain")
            .trim()
            .to_ascii_lowercase(),
        public_address: answer(answers, "public_address").trim().to_string(),
    };
    (form, wrong)
}

/// The form again, saying what is wrong with the name and password.
async fn answer_boxes(
    context: &Context,
    id: Option<i64>,
    form: &ConnectionForm,
    text: Text,
) -> Response {
    render(
        context,
        None,
        &[Problem {
            field: "secret",
            text,
        }],
        &Shown {
            id,
            form,
            confirm: None,
            waiting: false,
            found: None,
            next: None,
        },
    )
    .await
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
        ConnectionRefused::PublicAddress => {
            problem("public_address", Text::ConnectionPublicAddressRefused)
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
            found: None,
            next: None,
        },
    )
    .await
}

/// `POST /admin/connections`: add one.
pub async fn add(who: crate::auth::TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let (form, wrong) = form_from(&answers);
    if let Some(text) = wrong {
        return answer_boxes(&context, None, &form, text).await;
    }
    match context
        .state
        .connections()
        .add(&who, &form, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(id)) => {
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
            // Saved either way; then asked once, so the admin hears at once
            // whether Bottleship can reach it.
            let asked = tokio::time::timeout(
                std::time::Duration::from_secs(8),
                context.state.connections().check(id, now()),
            )
            .await;
            let notice = match asked {
                Ok(Ok(Some(Checked::Works | Checked::Answered(_)))) => "added_reached".to_string(),
                Ok(Ok(Some(Checked::Problem(problem)))) => {
                    format!("added_unreached&why={}", why_key(&problem))
                }
                Err(_) => "added_unreached&why=unreachable".to_string(),
                _ => "added".to_string(),
            };
            redirect(&format!("{}?notice={notice}&new={id}", ADMIN_CONNECTIONS))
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
        public_address: found.public_address.clone().unwrap_or_default(),
    };
    let message = (context.query.get("notice") == Some("zones")).then_some((
        NoticeKind::Done,
        Text::CameraZonesSaved,
        None,
    ));
    render(
        &context,
        message,
        &[],
        &Shown {
            id: Some(found.id),
            form: &form,
            confirm: None,
            waiting: false,
            found: None,
            next: None,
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
    let (mut form, wrong) = form_from(&answers);
    if let Some(text) = wrong {
        return answer_boxes(&context, Some(id), &form, text).await;
    }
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
    // Invites still waiting that also make an account in it (they keep
    // working, but not for this app).
    let at = now();
    let waiting_invites: i64 = context
        .state
        .db
        .read(move |db| crate::onboarding::waiting_invites_using(db, id, at))
        .await
        .unwrap_or(0);
    // Tiles or invites use it: say so first, and ask.
    if (found.tiles > 0 || waiting_invites > 0) && answer(&answers, "tiles_ok") != "1" {
        let ui = Ui::current();
        let main = html! {
            h1 { (ui.t(Text::ConnectionRemoveTitle)) (' ') (found.name) }
            @if found.tiles > 0 {
                p { (ui.t_with(Text::ConnectionRemoveTiles, &found.tiles.to_string())) }
            }
            @if waiting_invites > 0 {
                p { (ui.t_with(Text::ConnectionRemoveInvites, &waiting_invites.to_string())) }
            }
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

/// How a problem is carried in an address, without any of its detail.
fn why_key(problem: &crate::widgets::Problem) -> String {
    use crate::widgets::Problem;
    match problem {
        Problem::Unreachable(_) => "unreachable".to_string(),
        Problem::Refused => "refused".to_string(),
        Problem::Status(code) => format!("status{code}"),
        Problem::NoKey => "no_key".to_string(),
        _ => "unreadable".to_string(),
    }
}

/// The problem a `why` in an address stands for; anything else is
/// "unreadable".
fn why_problem(why: &str) -> crate::widgets::Problem {
    use crate::widgets::Problem;
    match why {
        "unreachable" => Problem::Unreachable(String::new()),
        "refused" => Problem::Refused,
        "no_key" => Problem::NoKey,
        other => other
            .strip_prefix("status")
            .and_then(|code| code.parse().ok())
            .map_or(Problem::Unreadable, Problem::Status),
    }
}

/// `POST /admin/connections/test`: ask the app typed on the form once,
/// without saving, and say what it answered.
pub async fn test(_who: crate::auth::TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").parse::<i64>().ok();
    let (mut form, wrong) = form_from(&answers);
    if let Some(text) = wrong {
        return answer_boxes(&context, id, &form, text).await;
    }
    // Unchanged trust in the same certificate needs no new confirmation.
    if form.own_certificate
        && form.confirmed_certificate.is_none()
        && let Some(id) = id
        && let Ok(Some(saved)) = context.state.connections().get(id).await
        && let Some(certificate) = saved.certificate
        && saved.address == form.address.trim().trim_end_matches('/')
    {
        form.confirmed_certificate = Some(crate::auth::hex(&certificate));
    }
    let tested = match context
        .state
        .connections()
        .test_form(id, &form, now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(Err(refusal)) => return answer_refusal(&context, id, &form, &refusal).await,
        Ok(Ok(tested)) => tested,
    };
    let ui = Ui::current();
    let message = match tested.checked {
        Checked::Works => {
            let mut said = tested.facts.join(crate::machines::words::LIST_JOIN);
            if !tested.libraries.is_empty() {
                if !said.is_empty() {
                    said.push(' ');
                }
                said.push_str(&ui.t_with(
                    Text::ConnectionTestLibraries,
                    &tested.libraries.join(crate::machines::words::LIST_JOIN),
                ));
            }
            (
                NoticeKind::Done,
                Text::ConnectionTestReached,
                Some(said).filter(|said| !said.is_empty()),
            )
        }
        Checked::Answered(status) => (
            NoticeKind::Done,
            Text::ConnectionAnswered,
            Some(status.to_string()),
        ),
        Checked::Problem(problem) => (
            NoticeKind::Important,
            problem.text(),
            problem.detail().map(str::to_string),
        ),
    };
    render(
        &context,
        Some(message),
        &[],
        &Shown {
            id,
            form: &form,
            confirm: None,
            waiting: false,
            found: None,
            next: None,
        },
    )
    .await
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
            found: None,
            next: None,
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

    #[test]
    fn a_name_and_a_password_are_joined_and_half_of_them_is_refused() {
        let typed = |form: &str| typed_secret(&FormAnswers::parse(form)).ok();
        assert_eq!(
            typed("secret_name=+sam+&secret_password=a%3ab%21c").as_deref(),
            Some("sam:a:b!c")
        );
        // Both empty: the key's own box, which keeps the saved one when empty.
        assert_eq!(typed("secret=abc123").as_deref(), Some("abc123"));
        assert_eq!(typed("secret_name=&secret_password=").as_deref(), Some(""));
        assert!(typed("secret_name=sam").is_none());
        assert!(typed("secret_password=hunter2&secret=abc").is_none());
        assert!(typed("secret_name=a%3ab&secret_password=c").is_none());
    }
}
