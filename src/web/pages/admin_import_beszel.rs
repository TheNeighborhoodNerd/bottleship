//! Settings → Server → Import, from Beszel (mockup approved 2026-12-23): its
//! hosts' alert limits, network monitors and alert addresses, from its
//! database. Everything is shown first, and nothing is saved before Import.
//! What was read waits in memory under a one-time ticket, for its admin
//! only: the form sends numbers of rows, never an address, as those hold
//! tokens.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::response::Response;
use maud::{Markup, html};

use crate::alerts::Destination;
use crate::auth::{Event, TwoStepAdminSession, record_admin_change, tell_admin};
use crate::imports::beszel::{self, Host, Refused, Setup};
use crate::imports::beszel_save::{self, Chosen, Done, To, With};
use crate::imports::words;
use crate::machines::{self, limits::Kind};
use crate::uptime::kuma::{KumaCheck, Planned, Why};
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_kuma::{self, Looked};
use crate::web::pages::common::{
    ADMIN_ALERTS_PAGE, ADMIN_IMPORT, ADMIN_IMPORT_BESZEL, ADMIN_IMPORT_BESZEL_CONFIRM,
    ADMIN_MACHINES, ADMIN_MACHINES_PORTAINER, ADMIN_UPTIME, answer, server_error,
};
use crate::web::pages::waiting::Waiting;
use crate::web::text::Text;
use crate::web::ui::{PageHead, Ui, hidden_field, page_head, page_titled};
use crate::web::{Context, Posted, PostedList, UploadedSite, now};

#[allow(clippy::cast_possible_truncation)]
pub const UPLOAD: usize = beszel::MAX_BYTES as usize + 16 * 1024;
/// A short answer for every host, check and address.
pub const LIST_FORM: usize = 128 * 1024;

/// What a host's list sends besides a host's id.
const LATER: &str = "later";
const LEAVE: &str = "leave";

/// The kinds of limits in the order of the table.
const KINDS: [Kind; 6] = [
    Kind::Cpu,
    Kind::Memory,
    Kind::Disk,
    Kind::Hot,
    Kind::Load,
    Kind::Network,
];

/// A read database, waiting for Import. No `Debug`: the addresses hold tokens.
struct Listing {
    hosts: Vec<Host>,
    checks: Vec<KumaCheck>,
    planned: Vec<Planned>,
    forbidden: HashSet<(String, u16)>,
    places: Vec<String>,
}

static WAITING: Waiting<Listing> = Waiting::new();

fn back() -> String {
    [ADMIN_IMPORT, "?from=beszel"].concat()
}

/// The file to choose, on the Import page and on this page when a file can't
/// be used.
pub(super) fn file_form(problem: Option<&str>) -> Markup {
    let hint = "beszel-file-hint";
    let said = if problem.is_some() {
        ["beszel-file-problem", hint].join(words::SPACE)
    } else {
        hint.to_owned()
    };
    html! {
        form method="post" action=(ADMIN_IMPORT_BESZEL) enctype="multipart/form-data" novalidate {
            div.field.file-drop.field-has-problem[problem.is_some()] {
                label.label for="beszel-file" { (words::BESZEL_FILE) }
                p.hint #beszel-file-hint { (words::BESZEL_FILE_HINT) }
                @if let Some(problem) = problem {
                    p.notice.notice-important #beszel-file-problem role="alert" { (problem) }
                }
                input.file-input #beszel-file type="file" name="file" accept=".db,.sqlite" autocomplete="off"
                    aria-describedby=(said) aria-invalid=[problem.map(|_| "true")];
            }
            (super::admin_import_known::button("beszel"))
            button.button type="submit" { (words::OPEN) }
        }
    }
}

fn refused(problem: &str) -> Response {
    let ui = Ui::current();
    let main = html! {
        p { a href=(back()) { (words::BACK) } }
        (page_head(&ui, words::BESZEL, PageHead::default()))
        section.card.part { (file_form(Some(problem))) }
    };
    page_titled(&ui, words::BESZEL, true, main)
}

fn why(refused: Refused) -> &'static str {
    match refused {
        Refused::NotBeszel => words::BESZEL_NOT_READ,
        Refused::NoHosts => words::BESZEL_NO_HOSTS,
        Refused::TooBig => words::BESZEL_TOO_BIG,
    }
}

/// `POST /admin/import/beszel`: an uploaded `data.db`. The temporary file is
/// deleted when `upload` goes, here, whatever happened.
pub async fn upload(
    who: TwoStepAdminSession,
    uploaded: Result<UploadedSite, Response>,
) -> Response {
    let UploadedSite { context, file, .. } = match uploaded {
        Ok(uploaded) => uploaded,
        Err(too_big) if too_big.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE => {
            return refused(words::BESZEL_TOO_BIG);
        }
        Err(response) => return response,
    };
    let Some(upload) = file else {
        return refused(words::NO_FILE);
    };
    let Some(path) = upload.file.path().map(Path::to_path_buf) else {
        return refused(words::BESZEL_NOT_READ);
    };
    let shown = found(&who, &context, path).await;
    drop(upload);
    shown.unwrap_or_else(refused)
}

/// What is in the database at `path`, from an upload or a copy from a host.
pub(super) async fn found(
    who: &TwoStepAdminSession,
    context: &Context,
    path: PathBuf,
) -> Result<Response, &'static str> {
    let setup = match tokio::task::spawn_blocking(move || beszel::read(&path)).await {
        Ok(read) => read.map_err(why)?,
        Err(_) => return Ok(server_error(crate::auth::AuthError::Interrupted)),
    };
    Ok(review(who, context, setup).await)
}

/// Each monitor once: two of Beszel's hosts can watch the same address.
fn each_once(hosts: &mut [Host]) -> Vec<KumaCheck> {
    let mut seen = HashSet::new();
    let mut checks = Vec::new();
    for host in hosts {
        for check in host.checks.drain(..) {
            let what = [
                &check.kind,
                &check.url,
                &check.hostname,
                &check.port.unwrap_or(0).to_string(),
                &check.dns_server,
            ]
            .map(|part| part.to_ascii_lowercase());
            if seen.insert(what) {
                checks.push(check);
            }
        }
    }
    checks
}

/// A host here a Beszel host's limits can go to.
struct Here {
    id: String,
    name: String,
    hostname: String,
}

/// What Bottleship has already.
struct Known {
    hosts: Vec<Here>,
    own_limits: bool,
    places: Vec<Destination>,
}

fn known(
    db: &rusqlite::Connection,
    who: crate::auth::AccountId,
    sealer: &crate::auth::GitSealer,
) -> rusqlite::Result<Known> {
    let co_admin = crate::auth::co_admin_name(db, who)?.is_some();
    let mut hosts = Vec::new();
    for machine in machines::list(db)? {
        // The owner's own hosts are not a Co-Admin's to change (#211).
        if !co_admin || machines::made_by_owner(db, &machine.id)? != Some(true) {
            hosts.push(Here {
                id: machine.id,
                name: machine.name,
                hostname: machine.hostname,
            });
        }
    }
    Ok(Known {
        hosts,
        own_limits: machines::limits::any(db)?,
        places: beszel_save::places_here(db, sealer)?,
    })
}

/// The host here with Beszel's name for it, else the one that says it is
/// called that. Each is matched once.
fn matched<'a>(hosts: &[Host], here: &'a [Here]) -> Vec<Option<&'a str>> {
    let mut taken = HashSet::new();
    hosts
        .iter()
        .map(|host| {
            let free = |one: &&Here| !taken.contains(one.id.as_str());
            let found = here
                .iter()
                .filter(free)
                .find(|one| one.name.eq_ignore_ascii_case(&host.name))
                .or_else(|| {
                    here.iter()
                        .filter(free)
                        .find(|one| one.hostname.eq_ignore_ascii_case(&host.name))
                })
                .map(|one| one.id.as_str());
            taken.extend(found);
            found
        })
        .collect()
}

async fn review(who: &TwoStepAdminSession, context: &Context, setup: Setup) -> Response {
    let Setup {
        mut hosts,
        places,
        other_places,
    } = setup;
    let sealer = context.state.auth.git_sealer();
    let account = who.account_id();
    let known = context
        .state
        .db
        .read(move |db| known(db, account, &sealer))
        .await;
    let known = match known {
        Ok(known) => known,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let looked = match admin_kuma::look(context, each_once(&mut hosts)).await {
        Ok(looked) => looked,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let mail = matches!(context.state.mail.is_set_up().await, Ok(true));
    let ui = Ui::current();
    let card = html! {
        (hosts_part(&hosts, &known))
        (checks_part(&ui, &looked))
        (places_part(&places, &other_places, &known.places, mail))
        h2 { (words::BESZEL_STAYS) }
        p { (words::BESZEL_STAYS_HINT) }
        @if let Some(others) = words::beszel_other_alerts(&hosts) { p { (others) } }
    };
    let Looked {
        checks,
        planned,
        forbidden,
        ..
    } = looked;
    let listing = Listing {
        hosts,
        checks,
        planned,
        forbidden,
        places,
    };
    let Some(ticket) = WAITING.keep(account.get(), Arc::new(listing), now()) else {
        return server_error(crate::auth::AuthError::Interrupted);
    };
    let main = html! {
        (page_head(&ui, words::BESZEL, PageHead::lead(words::BESZEL_LEAD)))
        section.card.part.import-found {
            form method="post" action=(ADMIN_IMPORT_BESZEL_CONFIRM) {
                (hidden_field("ticket", &ticket))
                (card)
                div.import-go {
                    button.button type="submit" { (words::HOST_IMPORT) }
                    a.button.button-secondary href=(back()) { (words::BESZEL_CANCEL) }
                }
            }
        }
    };
    page_titled(&ui, words::BESZEL, false, main)
}

fn hosts_part(hosts: &[Host], known: &Known) -> Markup {
    let kinds: Vec<Kind> = KINDS
        .into_iter()
        .filter(|kind| {
            hosts
                .iter()
                .any(|host| host.limits.iter().any(|limit| limit.kind == *kind))
        })
        .collect();
    let matched = matched(hosts, &known.hosts);
    let later: Vec<&str> = hosts
        .iter()
        .zip(&matched)
        .filter(|(host, here)| here.is_none() && !host.limits.is_empty())
        .map(|(host, _)| host.name.as_str())
        .collect();
    html! {
        h2 #beszel-hosts { (words::BESZEL_HOSTS) }
        p.hint { (words::BESZEL_HOSTS_HINT) }
        @if known.own_limits { p.hint { (words::BESZEL_REPLACES) } }
        (table_box("beszel-hosts", html! {
            table.import-rows {
                thead {
                    tr {
                        th scope="col" { (words::BESZEL_THERE) }
                        th scope="col" { (words::BESZEL_HERE) }
                        @for kind in &kinds { th scope="col" { (words::beszel_limit(*kind)) } }
                    }
                }
                tbody {
                    @for (index, (host, here)) in hosts.iter().zip(&matched).enumerate() {
                        tr {
                            th scope="row" { bdi { (host.name) } }
                            td {
                                select name=(["host-", &index.to_string()].concat()) autocomplete="off" aria-label=(words::beszel_host(&host.name)) {
                                    option value=(LATER) selected[here.is_none()] { (words::BESZEL_LATER) }
                                    @for one in &known.hosts {
                                        option value=(one.id) selected[*here == Some(one.id.as_str())] { (one.name) }
                                    }
                                    option value=(LEAVE) { (words::BESZEL_LEAVE) }
                                }
                            }
                            @for kind in &kinds {
                                td {
                                    @if let Some(limit) = host.limits.iter().find(|limit| limit.kind == *kind) {
                                        (words::beszel_pair(limit))
                                        @if limit.minutes > 0 { span.hint { (words::beszel_after(limit.minutes)) } }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }))
        @if !later.is_empty() { p.hint { (words::beszel_later(&later)) } }
    }
}

/// What a check is, without the address of one that can't come over: it can
/// hold a password.
fn check_state(ui: &Ui, one: &Planned) -> Markup {
    match &one.outcome {
        Ok(_) => html! {
            (words::BESZEL_NEW)
            @for note in one.notes.iter().filter_map(words::beszel_note) { span.hint { (note) } }
        },
        Err(Why::AlreadyChecked(_)) => html! { (words::BESZEL_HAVE) },
        Err(why) => admin_kuma::why_markup(ui, why),
    }
}

fn checks_part(ui: &Ui, looked: &Looked) -> Markup {
    if looked.checks.is_empty() {
        return html! {};
    }
    html! {
        h2 #beszel-checks { (words::BESZEL_CHECKS) }
        @if looked.not_checked > 0 {
            p.hint { (ui.t(Text::ImportNotChecked { count: looked.not_checked })) }
        }
        (table_box("beszel-checks", html! {
            table.import-rows {
                thead {
                    tr {
                        th scope="col" { span.visually-hidden { (words::BESZEL_USE) } }
                        th scope="col" { (words::BESZEL_WHAT) }
                        th scope="col" { (words::BESZEL_KIND) }
                        th scope="col" { (words::BESZEL_OFTEN) }
                        th scope="col" { span.visually-hidden { (words::BESZEL_STATE) } }
                    }
                }
                tbody {
                    @for (index, (check, one)) in looked.checks.iter().zip(&looked.planned).enumerate() {
                        @let what = words::beszel_what(check);
                        tr.import-off[one.outcome.is_err()] {
                            td { (tick("check", index, &what, one.outcome.is_ok())) }
                            th scope="row" { bdi { (what) } }
                            td { (words::beszel_kind(check)) }
                            td { (words::beszel_every(one.timing.every_minutes)) }
                            td { (check_state(ui, one)) }
                        }
                    }
                }
            }
        }))
    }
}

/// A row's tick; one that can't come over is there, but switched off.
fn tick(name: &str, index: usize, what: &str, can: bool) -> Markup {
    html! {
        input type="checkbox" name=(name) value=(index) checked[can] disabled[!can] autocomplete="off" aria-label=(words::use_name(what));
    }
}

fn places_part(places: &[String], others: &[String], here: &[Destination], mail: bool) -> Markup {
    if places.is_empty() && others.is_empty() {
        return html! {};
    }
    html! {
        h2 #beszel-places { (words::BESZEL_PLACES) }
        p.hint { (words::BESZEL_PLACES_HINT) }
        (table_box("beszel-places", html! {
            table.import-rows {
                thead.visually-hidden {
                    tr {
                        th scope="col" { (words::BESZEL_USE) }
                        th scope="col" { (words::BESZEL_SERVICE) }
                        th scope="col" { (words::BESZEL_ADDRESS) }
                    }
                }
                tbody {
                    @for (index, place) in places.iter().enumerate().filter_map(|(index, typed)| Some((index, Destination::parse(typed)?))) {
                        @let have = here.contains(&place);
                        @let service = words::beszel_service(place.service());
                        tr.import-off[have] {
                            td { (tick("place", index, &[&service, words::SPACE, &place.shown()].concat(), !have)) }
                            th scope="row" { (service) }
                            td {
                                bdi { (place.shown()) }
                                @if have { span.hint { (words::BESZEL_HAVE) } }
                                @else if !mail && matches!(place, Destination::Email { .. }) { span.hint { (words::BESZEL_NO_MAIL) } }
                            }
                        }
                    }
                    @for (index, service) in others.iter().enumerate() {
                        @let service = words::beszel_service(service);
                        tr.import-off {
                            td { (tick("other", index, &service, false)) }
                            th scope="row" { (service) }
                            td { (words::BESZEL_CANT_SEND) }
                        }
                    }
                }
            }
        }))
    }
}

/// The ticked rows of `name`.
fn ticked(answers: &crate::web::form::FormAnswers, name: &str) -> HashSet<usize> {
    answers
        .all(name)
        .filter_map(|index| index.parse().ok())
        .collect()
}

fn chosen(listing: &Listing, answers: &crate::web::form::FormAnswers) -> Chosen {
    let hosts = listing
        .hosts
        .iter()
        .enumerate()
        .filter_map(|(index, host)| {
            let to = match answer(answers, &["host-", &index.to_string()].concat()) {
                "" | LEAVE => return None,
                LATER => To::Later,
                id => To::Machine(id.to_owned()),
            };
            Some((host.clone(), to))
        })
        .collect();
    let checks = ticked(answers, "check");
    let (checks, reviewed) = listing
        .checks
        .iter()
        .zip(&listing.planned)
        .enumerate()
        .filter(|(index, _)| checks.contains(index))
        .map(|(_, (check, one))| (check.clone(), one.clone()))
        .unzip();
    let places = ticked(answers, "place");
    Chosen {
        hosts,
        checks,
        reviewed,
        forbidden: listing.forbidden.clone(),
        places: listing
            .places
            .iter()
            .enumerate()
            .filter(|(index, _)| places.contains(index))
            .map(|(_, place)| place.clone())
            .collect(),
    }
}

/// `POST /admin/import/beszel/confirm`: saves what was chosen, all of it or
/// nothing.
pub async fn confirm(who: TwoStepAdminSession, posted: PostedList) -> Response {
    let PostedList { context, answers } = posted;
    // Kept from here: the form after "Confirm it's you" keeps fewer answers
    // than this list can have.
    let kept = answers.clone();
    let context = match crate::web::confirm::confirmed(
        Posted { context, answers },
        ADMIN_IMPORT_BESZEL_CONFIRM,
    )
    .await
    {
        Ok(posted) => posted.context,
        Err(response) => return response,
    };
    let (account, at, from) = (who.account_id(), now(), context.from);
    let Some(listing) = WAITING.take(answer(&kept, "ticket"), account.get(), at) else {
        return refused(words::BESZEL_EXPIRED);
    };
    let chosen = chosen(&listing, &kept);
    let sealer = context.state.auth.git_sealer();
    let admin = who.as_admin();
    let site = context.site();
    let saved = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let with = With {
                who: account,
                sealer: &sealer,
                kinds: &super::admin_alerts::TICKED_FOR_NEW,
                site,
                now: at,
            };
            let Some(done) = beszel_save::save(&transaction, &chosen, &with)? else {
                return Ok(None);
            };
            // The import looks for these itself, as soon as they are saved.
            for (app, _, _) in &done.made.apps {
                crate::icons::queue::skip(&transaction, *app)?;
            }
            if done.changed() {
                let said = words::beszel_log(&done);
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    words::BESZEL_LOG_SUBJECT,
                    Some(("", &said)),
                    from,
                )?;
                tell_admin(&transaction, account, at, |co_admin| {
                    words::co_admin_beszel(co_admin, &said)
                })?;
            }
            transaction.commit()?;
            let watching = if done.places > 0 {
                super::admin_alerts::watching(db, &sealer, at)
            } else {
                None
            };
            Ok(Some((done, watching)))
        })
        .await;
    let (done, watching) = match saved {
        Ok(Some(saved)) => saved,
        Ok(None) => return server_error(crate::auth::AuthError::Interrupted),
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    super::admin_alerts::tell_watcher(&context, watching);
    admin_kuma::fetch_icons(&who, &context, &done.made.apps).await;
    done_page(&done)
}

fn done_page(done: &Done) -> Response {
    let ui = Ui::current();
    let main = html! {
        (page_head(&ui, words::BESZEL, PageHead::default()))
        section.card.part.import-found {
            @if done.changed() {
                p role="status" { strong { (words::BESZEL_IMPORTED) } (' ') (words::beszel_done(done)) }
            } @else {
                p role="status" { (words::BESZEL_NOTHING) }
            }
            @if !done.refused.is_empty() { p { (words::beszel_refused(&done.refused)) } }
            @if !done.made.refused_now.is_empty() { p { (words::beszel_checks_refused(&done.made.refused_now)) } }
            (admin_kuma::stays_off_markup(&ui, &done.made.stays_off))
            @if done.checks() + done.places > 0 {
                p.import-go {
                    @if done.checks() > 0 { a href=(ADMIN_UPTIME) { (words::BESZEL_TO_CHECKS) } }
                    @if done.places > 0 { a href=(ADMIN_ALERTS_PAGE) { (words::BESZEL_TO_ALERTS) } }
                }
            }
            @if !done.missing.is_empty() {
                h2 #beszel-missing { (words::beszel_missing(done.missing.len())) }
                (table_box("beszel-missing", html! {
                    table.import-rows {
                        tbody {
                            @for (name, address, waits) in &done.missing {
                                tr {
                                    th scope="row" { bdi { (name) } }
                                    td { bdi { (address) } }
                                    td { @if *waits { (words::BESZEL_WAITS) } }
                                }
                            }
                        }
                    }
                }))
                p { (words::BESZEL_BY_THEMSELVES) }
                div.import-go {
                    a.button href=(ADMIN_MACHINES) { (words::beszel_by_hand(done.missing.len())) }
                    a.button.button-secondary href=(ADMIN_MACHINES_PORTAINER) { (words::beszel_through_portainer(done.missing.len())) }
                }
            }
            @if done.missing.is_empty() { p { a href=(back()) { (words::BACK) } } }
        }
    };
    page_titled(&ui, words::BESZEL, false, main)
}
