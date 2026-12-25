//! Settings → Host settings, "Several, through Portainer" (0.0.6): connect, choose
//! hosts, done. The work is in [`crate::machines::portainer`]; the token is
//! only ever in the form that sends it, never in a page or an address.

use axum::http::{HeaderName, HeaderValue};
use axum::response::Response;
use maud::{Markup, html};

use super::admin_machines::{ALLOW_GROUPS, address_ok, allow_list, own_address};
use super::common::{
    ADMIN_MACHINES, ADMIN_MACHINES_PORTAINER, ADMIN_MACHINES_PORTAINER_ADD,
    ADMIN_MACHINES_PORTAINER_BACK, ADMIN_MACHINES_PORTAINER_CERTIFICATE, answer, redirect,
};
use crate::auth::{AdminSession, TwoStepAdminSession};
use crate::machines::portainer::{self, Asker, Host, HostState, Progress, Row, Shown};
use crate::machines::{portainer_words as words, words as host_words};
use crate::web::confirm::Confirmed;
use crate::web::text::Text;
use crate::web::ui::{Ui, gated, hidden_field, page, two_factor_gate};
use crate::web::{Context, Posted};

/// "One host" or "Several, through Portainer", above either form.
pub(super) fn ways(several: bool) -> Markup {
    let one = if several {
        [ADMIN_MACHINES, "#add"].concat()
    } else {
        "#add".to_string()
    };
    html! {
        h2 #add { (words::ADD_HOSTS) }
        nav.host-ways aria-label=(words::WAYS) {
            a href=(one) aria-current=[(!several).then_some("true")] { (words::WAY_ONE) }
            a href=(ADMIN_MACHINES_PORTAINER) aria-current=[several.then_some("true")] { (words::WAY_SEVERAL) }
        }
    }
}

fn frame(step: usize, problem: Option<&str>, body: Markup) -> Response {
    let ui = Ui::current();
    let main = html! {
        (crate::web::ui::page_head(&ui, host_words::SETTINGS_TITLE, crate::web::ui::PageHead::lead(host_words::INTRO).more(host_words::INTRO_MORE)))
        (ways(true))
        section.card.host-steps {
            ol.host-steps-list {
                @for (place, name) in words::STEPS.iter().enumerate() {
                    li aria-current=[(place == step).then_some("step")] { (place + 1) ('.') (' ') (name) }
                }
            }
            @if let Some(problem) = problem {
                p.notice.notice-important role="alert" {
                    strong.notice-label { (ui.t(Text::NoticeImportant)) }
                   (' ')
                    (problem)
                }
            }
            (body)
        }
    };
    page(&ui, Text::AdminMachinesLink, problem.is_some(), main)
}

/// `GET /admin/machines/portainer`: the step `?at=` is at, or the first.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let can_change = super::common::two_step(&context);
    let Some(id) = context.query.get("at") else {
        let address = context.query.get("address").unwrap_or_default();
        return connect_page(can_change, None, address);
    };
    match portainer::shown(id, who.account_id()) {
        None => connect_page(can_change, Some(words::GONE), ""),
        Some(Shown::Certificate {
            address,
            fingerprint,
        }) => certificate_page(id, &address, &fingerprint),
        Some(Shown::Choose(hosts)) => {
            choose_page(id, &hosts, None, &own_address(&context), &Picked::first())
        }
        Some(Shown::Rows { address, rows }) => rows_page(&address, &rows),
    }
}

fn step_address(id: &str) -> String {
    [ADMIN_MACHINES_PORTAINER, "?at=", id].concat()
}

fn connect_page(can_change: bool, problem: Option<&str>, address: &str) -> Response {
    let ui = Ui::current();
    frame(
        0,
        problem,
        html! {
            p { (words::INTRO) }
            @if !can_change { (two_factor_gate(&ui, Text::MachinesNeedTwoStep)) }
            (gated(&ui, can_change, html! {
            form method="post" action=(ADMIN_MACHINES_PORTAINER) novalidate {
                div.host-steps-two {
                    div.field {
                        label.label for="portainer" { (words::ADDRESS) }
                        p.hint #portainer-hint { (words::ADDRESS_HINT) }
                        input.text-input type="text" id="portainer" name="portainer" value=(address)
                            placeholder="https://192.168.1.20:9443" autocomplete="off" autocapitalize="off"
                            spellcheck="false" aria-describedby="portainer-hint";
                    }
                    div.field {
                        label.label for="token" { (words::TOKEN) }
                        p.hint #token-hint { (words::TOKEN_HINT) }
                        input.text-input type="password" id="token" name="token" autocomplete="off"
                            autocapitalize="off" spellcheck="false" aria-describedby="token-hint";
                    }
                }
                p.hint { (words::TOKEN_NOTE) }
                button.button type="submit" { (words::FIND) }
            }
            }))
        },
    )
}

/// `POST /admin/machines/portainer`: finds the hosts.
pub async fn find(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let address = answer(&answers, "portainer").trim().to_string();
    let token = answer(&answers, "token").trim();
    if token.is_empty() {
        return connect_page(true, Some(words::TOKEN_MISSING), &address);
    }
    match portainer::find(&context.state.db, who.account_id(), &address, token).await {
        Ok(id) => redirect(&step_address(&id)),
        Err(why) => connect_page(true, Some(&why), &address),
    }
}

fn certificate_page(id: &str, address: &str, fingerprint: &[u8]) -> Response {
    frame(
        0,
        None,
        html! {
            h3.host-steps-ask { (words::CERTIFICATE_HEADING) }
            p { strong { (address) } }
            p { (words::CERTIFICATE) }
            p { code.fingerprint { (crate::connections::shown_fingerprint(fingerprint)) } }
            div.host-steps-buttons {
                form method="post" action=(ADMIN_MACHINES_PORTAINER_CERTIFICATE) {
                    (hidden_field("at", id))
                    button.button type="submit" { (words::CERTIFICATE_YES) }
                }
                (back_form(id))
            }
        },
    )
}

/// `POST /admin/machines/portainer/certificate`: the admin says it is theirs.
pub async fn certificate(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "at");
    match portainer::confirm(&context.state.db, who.account_id(), id).await {
        Ok(id) => redirect(&step_address(&id)),
        Err(why) => connect_page(true, Some(&why), ""),
    }
}

fn back_form(id: &str) -> Markup {
    html! {
        form method="post" action=(ADMIN_MACHINES_PORTAINER_BACK) {
            (hidden_field("at", id))
            button.button.button-secondary type="submit" { (words::BACK) }
        }
    }
}

/// `POST /admin/machines/portainer/back`: forgets the token and starts over.
pub async fn back(who: TwoStepAdminSession, posted: Posted) -> Response {
    portainer::forget(answer(&posted.answers, "at"), who.account_id());
    redirect(ADMIN_MACHINES_PORTAINER)
}

/// What is ticked under step 2.
struct Picked {
    /// `None`: every host that can be added.
    hosts: Option<Vec<i64>>,
    may: May,
    allow: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum May {
    Look,
    Care,
    Each,
}

const CARE: [&str; 3] = ["start", "stop", "restart"];

impl Picked {
    fn first() -> Self {
        Self {
            hosts: None,
            may: May::Care,
            allow: host_words::FIRST_ALLOW
                .iter()
                .chain(&CARE)
                .map(|word| (*word).to_string())
                .collect(),
        }
    }

    fn from(answers: &crate::web::form::FormAnswers) -> Self {
        Self {
            hosts: Some(
                answers
                    .all("host")
                    .filter_map(|id| id.parse().ok())
                    .collect(),
            ),
            may: match answer(answers, "may") {
                "look" => May::Look,
                "each" => May::Each,
                _ => May::Care,
            },
            allow: answers
                .all("allow")
                .filter(|word| offered(word))
                .map(str::to_string)
                .collect(),
        }
    }

    fn list(&self) -> String {
        let look = host_words::FIRST_ALLOW;
        match self.may {
            May::Look => allow_list(&look),
            May::Care => allow_list(&[&look[..], &CARE[..]].concat()),
            May::Each => allow_list(&self.allow),
        }
    }
}

/// What a host added this way can't do from the start (#628): the host's own
/// network, a socket that can be missing after a restart, or the system bus,
/// which Podman's Ghostship would hold as root.
/// Its page writes the file for them.
const NEEDS_THE_FILE: [&str; 9] = [
    "sweep",
    "services",
    "identify",
    "hostwatch",
    "lldp",
    "vms",
    "disks_read",
    "network_read",
    "accounts_read",
];

/// A word that works with nothing more set up on the host, and that the host
/// lets Bottleship take away again.
fn offered(word: &str) -> bool {
    host_words::allow_needs(word).is_none()
        && !NEEDS_THE_FILE.contains(&word)
        && ALLOW_GROUPS.iter().any(|(_, group)| group.contains(&word))
}

fn state_pill(state: HostState) -> Markup {
    let (look, said) = match state {
        HostState::Ready => ("state-up", words::READY),
        HostState::Already => ("state-quiet", words::ALREADY),
        HostState::HasGhostship => ("state-quiet", words::HAS_GHOSTSHIP),
        HostState::OwnUser => ("state-quiet", words::OWN_USER),
        HostState::NotLinux => ("state-quiet", words::NOT_LINUX),
        HostState::NotReached => ("state-down", words::NOT_REACHED),
    };
    pill(look, said)
}

fn pill(look: &str, said: &str) -> Markup {
    html! { span.state-pill.(look) { (said) } }
}

fn choose_page(
    id: &str,
    hosts: &[Host],
    problem: Option<&str>,
    ours: &str,
    picked: &Picked,
) -> Response {
    if hosts.is_empty() {
        return frame(1, None, html! { p { (words::NONE_FOUND) } (back_form(id)) });
    }
    let ready = |host: &Host| host.state == HostState::Ready;
    let ticked = |host: &Host| {
        ready(host)
            && picked
                .hosts
                .as_ref()
                .is_none_or(|hosts| hosts.contains(&host.id))
    };
    let count = hosts.iter().filter(|host| ticked(host)).count();
    let (before, after) = words::add_button(count);
    let table = html! {
        div.table-wrap {
            table.host-steps-table {
                thead { tr {
                    td {}
                    th scope="col" { (words::COL_HOST) }
                    th scope="col" { (words::COL_RUNS) }
                    th scope="col" { (words::COL_CONTAINERS) }
                    th scope="col" { (words::COL_STATE) }
                } }
                tbody {
                    @for host in hosts {
                        @let field = format!("host-{}", host.id);
                        tr.host-steps-off[!ready(host)] {
                            td.pick-cell {
                                input.pick-box type="checkbox" name="host" value=(host.id) id=(field)
                                    checked[ticked(host)] disabled[!ready(host)] aria-label=(host.name);
                            }
                            th scope="row" { label for=(field) { (host.name) } }
                            td { (words::runs(host.podman, host.own_user)) }
                            td { @if let Some(count) = host.running { (words::running(count)) } }
                            td { (state_pill(host.state)) }
                        }
                    }
                }
            }
        }
    };
    if !hosts.iter().any(ready) {
        return frame(
            1,
            None,
            html! { (table) p { (words::NONE_READY) } (back_form(id)) },
        );
    }
    let may = |value: &str, this: May, said: &str| {
        html! {
            input type="radio" name="may" value=(value) id={ "may-" (value) } checked[picked.may == this];
            label for={ "may-" (value) } { (said) }
        }
    };
    frame(
        1,
        problem,
        html! {
            form method="post" action=(ADMIN_MACHINES_PORTAINER_ADD) novalidate {
                (hidden_field("at", id))
                (table)
                fieldset.host-steps-may {
                    legend { (words::MAY) }
                    div.pick {
                        (may("look", May::Look, words::MAY_LOOK))
                        (may("care", May::Care, words::MAY_CARE))
                        (may("each", May::Each, words::MAY_EACH))
                    }
                    p.hint { (words::MAY_HINT) }
                    div.add-allow.host-steps-each {
                        p.hint { (words::MAY_EACH_HINT) }
                        div.perm-grid {
                            @for (title, group) in ALLOW_GROUPS {
                                div.perm-group {
                                    h3 { (title) }
                                    @for word in group.iter().filter(|word| offered(word)) {
                                        @let field = format!("each-{word}");
                                        div.perm {
                                            input type="checkbox" name="allow" value=(word) id=(field)
                                                checked[picked.allow.iter().any(|one| one == word)];
                                            label for=(field) title=(host_words::allow_word(word)) { (host_words::allow_short(word)) }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div.field {
                    label.label for="address" { (words::OUR_ADDRESS) }
                    input.text-input type="text" id="address" name="address" value=(ours)
                        autocomplete="off" autocapitalize="off" spellcheck="false";
                }
                p.hint { (words::WHAT_HAPPENS) }
                p.hint { (words::SOCKET_ALWAYS) }
                p.hint { (words::LOOKS_ALWAYS) }
                div.host-steps-buttons {
                    button.button type="submit" {
                        span { (before) (' ') span data-hosts-ticked { (count) } (' ') span data-hosts-word { (after) } }
                    }
                    // The same form, so nothing more is asked: it only forgets.
                    button.button.button-secondary type="submit" formaction=(ADMIN_MACHINES_PORTAINER_BACK) { (words::BACK) }
                }
            }
        },
    )
}

/// `POST /admin/machines/portainer/add`: starts adding the ticked hosts.
pub async fn add(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "at");
    let picked = Picked::from(&answers);
    let ours = answer(&answers, "address")
        .trim()
        .trim_end_matches('/')
        .to_string();
    let Some(shown) = portainer::shown(id, who.account_id()) else {
        return connect_page(true, Some(words::GONE), "");
    };
    let Shown::Choose(hosts) = shown else {
        // Sent twice: the first one is under way.
        return redirect(&step_address(id));
    };
    let ticked = picked.hosts.clone().unwrap_or_default();
    let problem = if !address_ok(&ours) {
        Some(Ui::current().t(Text::MachineAddressBad).into_owned())
    } else if ticked.is_empty() || (picked.may == May::Each && picked.allow.is_empty()) {
        Some(
            if ticked.is_empty() {
                words::NONE_TICKED
            } else {
                words::NOTHING_ALLOWED
            }
            .to_string(),
        )
    } else {
        None
    };
    if let Some(problem) = problem {
        return choose_page(id, &hosts, Some(&problem), &ours, &picked);
    }
    let asker = Asker {
        admin: who.as_admin(),
        from: context.from,
    };
    if !portainer::add(&context.state.db, asker, id, &ticked, &ours, &picked.list()) {
        return choose_page(id, &hosts, Some(words::NONE_TICKED), &ours, &picked);
    }
    redirect(&step_address(id))
}

fn rows_page(address: &str, rows: &[Row]) -> Response {
    let working = rows
        .iter()
        .any(|row| matches!(row.progress, Progress::Working(_)));
    let connected = rows
        .iter()
        .filter(|row| matches!(row.progress, Progress::Connected { .. }))
        .count();
    let failed: Vec<&str> = rows
        .iter()
        .filter(|row| matches!(row.progress, Progress::Failed(_)))
        .map(|row| row.name.as_str())
        .collect();
    let no_restart: Vec<&str> = rows
        .iter()
        .filter(|row| {
            matches!(
                row.progress,
                Progress::Connected {
                    needs_restart_service: true,
                    ..
                }
            )
        })
        .map(|row| row.name.as_str())
        .collect();
    let again = {
        let query: String = form_urlencoded::Serializer::new(String::new())
            .append_pair("address", address)
            .finish();
        [ADMIN_MACHINES_PORTAINER, "?", &query].concat()
    };
    let mut response = frame(
        2,
        None,
        html! {
            @if working {
                p { (words::WORKING) }
            } @else {
                p { strong { (words::connected(connected, rows.len())) } (' ') (words::FORGOTTEN) }
            }
            div.table-wrap {
                table.host-steps-table {
                    thead { tr {
                        th scope="col" { (words::COL_HOST) }
                        th scope="col" { (words::COL_STATE) }
                        th scope="col" { (words::COL_CONTAINERS) }
                        th scope="col" { (words::COL_DISKS) }
                        th scope="col" { (words::COL_DRIVES) }
                    } }
                    tbody {
                        @for row in rows {
                            tr {
                                th scope="row" { (row.name) }
                                @match &row.progress {
                                    Progress::Working(what) => {
                                        td { (pill("quiet", what)) }
                                        td {} td {} td {}
                                    }
                                    Progress::Connected { disks, .. } => {
                                        td { (pill("state-up", words::CONNECTED)) }
                                        td { @if let Some(count) = row.running { (count) } }
                                        td { @if !disks.is_empty() { (words::disks(disks)) } }
                                        td { (words::DRIVES_NOT_SET_UP) }
                                    }
                                    Progress::Failed(why) => {
                                        td { (pill("state-down", words::NOT_ADDED)) }
                                        td {}
                                        td colspan="2" { (why) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            @if !working {
                @if !no_restart.is_empty() {
                    p { (words::restart_note(&no_restart)) }
                    pre { code { (words::RESTART_COMMAND) } }
                }
                @if connected > 0 { p.hint { (words::DRIVES_NOTE) } }
                div.host-steps-buttons {
                    a.button href=(ADMIN_MACHINES) { (words::SEE_HOSTS) }
                    @if !failed.is_empty() {
                        a.button.button-secondary href=(again) { (words::try_again(&failed)) }
                    }
                }
            }
        },
    );
    // Looks again every two seconds until all are done, with no script needed.
    if working {
        response.headers_mut().insert(
            HeaderName::from_static("refresh"),
            HeaderValue::from_static("2"),
        );
    }
    response
}
