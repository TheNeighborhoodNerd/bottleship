//! Import checks from Uptime Kuma (#486), reached from Status → Add a
//! check: upload Kuma's `kuma.db` (Kuma 2) or its JSON backup (Kuma 1),
//! see what each check becomes and what is left out, and save nothing until
//! Confirm. The upload is written to a temporary file in the data folder,
//! read off the request threads, and deleted at once; what was read waits
//! under a one-time ticket, for its admin only.
//!
//! It adds checks, so Confirm asks what adding one by hand asks: an admin
//! with two-factor, "Confirm it's you", and the Admin told when a Co-Admin
//! does it.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, TwoStepAdminSession};
use crate::dashboards::check::{LookedUp, look_up_all};
use crate::uptime::kuma::{self, Becomes, KumaCheck, Note, Planned, Refused, Why};
use crate::uptime::probes::Probe;
use crate::uptime::removed::Removed;
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_MONITOR, ADMIN_UPTIME, ADMIN_UPTIME_IMPORT, ADMIN_UPTIME_IMPORT_CONFIRM, answer,
    redirect, server_error, tell_admin_after,
};
use crate::web::text::Text;
use crate::web::ui::{
    FileField, NoticeKind, Ui, file_field, hidden_field, notice, page, submit_button,
};
use crate::web::{Context, Posted, UploadedSite, now};

/// The biggest upload taken (the route's limit): Kuma's database, and a
/// little room for the form around it.
pub const MAX_UPLOAD: usize = kuma::MAX_DB_BYTES as usize + 16 * 1024;
const FIELD: &str = "kuma";

/// A read file waiting for Confirm.
struct Pending {
    account: i64,
    made: i64,
    checks: Vec<KumaCheck>,
    planned: Vec<Planned>,
    forbidden: HashSet<(String, u16)>,
}

static WAITING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(Mutex::default);
const WAIT_SECONDS: i64 = 30 * 60;
const MOST_WAITING: usize = 5;
/// How long fetching the icons may take, all together.
const ICONS: Duration = Duration::from_secs(45);

/// Keeps a read file under a new ticket: one per account (a new upload
/// replaces the last), a few at most.
fn keep_waiting(pending: Pending) -> Option<String> {
    let ticket = crate::auth::random_bytes::<16>()
        .ok()
        .map(|bytes| crate::auth::hex(&bytes))?;
    let mut waiting = WAITING.lock().ok()?;
    let at = pending.made;
    waiting.retain(|_, kept| at - kept.made < WAIT_SECONDS && kept.account != pending.account);
    if waiting.len() >= MOST_WAITING {
        let oldest = waiting
            .iter()
            .min_by_key(|(_, kept)| kept.made)
            .map(|(ticket, _)| ticket.clone())?;
        waiting.remove(&oldest);
    }
    waiting.insert(ticket.clone(), pending);
    Some(ticket)
}

/// The waiting file, once, for the account that uploaded it and in time.
fn take_waiting(ticket: &str, account: i64, at: i64) -> Option<Pending> {
    let mut waiting = WAITING.lock().ok()?;
    if waiting.get(ticket)?.account != account {
        return None;
    }
    let pending = waiting.remove(ticket)?;
    (at - pending.made < WAIT_SECONDS).then_some(pending)
}

/// `GET /admin/uptime/import`: the upload form.
pub async fn show(_: AdminSession, context: Context) -> Response {
    let ui = Ui::current();
    let message = match context.query.get("notice") {
        Some("expired") => Some(Text::KumaExpired),
        _ => None,
    };
    let host = on_hosts(&context).await;
    let two_step = super::common::two_step(&context);
    upload_page(&ui, two_step, &host, None, message)
}

async fn on_hosts(context: &Context) -> maud::Markup {
    let kuma = ghostship_proto::app_files::App::UptimeKuma;
    super::admin_import_host::part(context, kuma).await
}

/// `host`: the hosts Kuma was found on, to bring it from.
fn upload_page(
    ui: &Ui,
    two_step: bool,
    host: &maud::Markup,
    problem: Option<Text>,
    message: Option<Text>,
) -> Response {
    let main = html! {
        p { a href=(ADMIN_UPTIME) { (ui.t(Text::UptimeBackToChecks)) } }
        h1 { (ui.t(Text::KumaImportTitle)) }
        @if let Some(message) = message {
            (notice(ui, NoticeKind::Important, message))
        }
        p { (ui.t(Text::KumaImportIntro)) }
        // Said before a file is chosen, not after it has gone up.
        @if !two_step {
            (crate::web::ui::two_factor_gate(ui, Text::ImportNeedsTwoStep))
        }
        (host)
        @if !host.0.is_empty() { h2 { (crate::imports::words::FROM_HERE) } }
        ul {
            li { (ui.t(Text::KumaImportHowKuma2)) }
            li { (ui.t(Text::KumaImportHowKuma1)) }
        }
        form method="post" action=(ADMIN_UPTIME_IMPORT) enctype="multipart/form-data" novalidate {
            (file_field(ui, &FileField {
                name: FIELD,
                label: Text::KumaImportFileLabel,
                hint: None,
                problem,
                accept: ".db,.json,.sqlite,application/json",
            }))
            (super::admin_import_known::button("kuma"))
            (submit_button(ui, Text::KumaImportReadButton))
        }
        script src=(crate::web::assets::IMPORT_KNOWN_SCRIPT_PATH) defer {}
    };
    page(ui, Text::KumaImportTitle, false, main)
}

/// Reads the uploaded file: Kuma's database if it starts like one, else
/// its JSON backup. The temporary file is deleted when `upload` is dropped,
/// here, whatever happened.
fn read_upload(mut upload: crate::sites::Upload) -> Result<Vec<KumaCheck>, Refused> {
    let written = upload.file.written();
    let mut file = upload.file.reopen().map_err(|_| Refused::NotKuma)?;
    let mut head = [0u8; 16];
    let mut got = 0;
    while got < head.len() {
        match file.read(head.get_mut(got..).unwrap_or_default()) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(_) => return Err(Refused::NotKuma),
        }
    }
    if crate::upload_db::looks_like_sqlite(head.get(..got).unwrap_or_default()) {
        if written > kuma::MAX_DB_BYTES {
            return Err(Refused::TooMuch);
        }
        drop(file);
        let path = upload.file.path().ok_or(Refused::NotKuma)?.to_path_buf();
        return kuma::read_db(&path);
    }
    if written > kuma::MAX_JSON_BYTES as u64 {
        return Err(Refused::JsonTooBig);
    }
    let mut bytes = head.get(..got).unwrap_or_default().to_vec();
    file.take(kuma::MAX_JSON_BYTES as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| Refused::NotKuma)?;
    let first = bytes.iter().find(|byte| !byte.is_ascii_whitespace());
    if first != Some(&b'{') {
        return Err(Refused::NotKuma);
    }
    kuma::read_json(&bytes)
}

fn refused_text(refused: Refused) -> Text {
    match refused {
        Refused::NotKuma | Refused::NotKumaDb => Text::KumaNotKuma,
        Refused::NoChecks => Text::KumaNoChecks,
        Refused::TooMuch => Text::KumaTooBig,
        Refused::NotKumaJson => Text::KumaNotKumaJson,
        Refused::JsonTooBig => Text::KumaJsonTooBig,
        Refused::TooManyChecks => Text::KumaTooManyChecks {
            most: kuma::MAX_CHECKS,
        },
    }
}

/// `POST /admin/uptime/import`: reads the file and shows what it becomes.
pub async fn read(who: AdminSession, uploaded: Result<UploadedSite, Response>) -> Response {
    let ui = Ui::current();
    // Over the route's limit, reading stops with "too large": the page
    // says how to make Kuma's file smaller, rather than a bare error.
    let UploadedSite { context, file, .. } = match uploaded {
        Ok(uploaded) => uploaded,
        Err(refused) if refused.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE => {
            return upload_page(&ui, true, &html! {}, Some(Text::KumaTooBig), None);
        }
        Err(refused) => return refused,
    };
    let Some(upload) = file else {
        let host = on_hosts(&context).await;
        let two_step = super::common::two_step(&context);
        return upload_page(&ui, two_step, &host, Some(Text::KumaNoFile), None);
    };
    let checks = match tokio::task::spawn_blocking(move || read_upload(upload)).await {
        Ok(Ok(checks)) => checks,
        Ok(Err(refused)) => {
            let host = on_hosts(&context).await;
            let two_step = super::common::two_step(&context);
            return upload_page(&ui, two_step, &host, Some(refused_text(refused)), None);
        }
        Err(_) => return server_error(crate::auth::AuthError::Interrupted),
    };
    review(&who, &context, checks).await
}

/// The same for a copy from the host Kuma runs on.
pub(super) async fn read_copy(
    who: &AdminSession,
    context: &Context,
    path: std::path::PathBuf,
) -> Result<Response, Text> {
    match tokio::task::spawn_blocking(move || kuma::read_db(&path)).await {
        Ok(Ok(checks)) => Ok(review(who, context, checks).await),
        Ok(Err(refused)) => Err(refused_text(refused)),
        Err(_) => Ok(server_error(crate::auth::AuthError::Interrupted)),
    }
}

/// Read checks, what each becomes, and the machines never connected to.
pub(super) struct Looked {
    pub checks: Vec<KumaCheck>,
    pub planned: Vec<Planned>,
    pub forbidden: HashSet<(String, u16)>,
    /// How many addresses weren't looked up in time.
    pub not_checked: usize,
}

/// Plans checks and looks up every machine as when one is typed; those
/// Bottleship never connects to are left out. One not looked up in time is
/// kept: every check asks again.
pub(super) async fn look(
    context: &Context,
    mut checks: Vec<KumaCheck>,
) -> Result<Looked, crate::db::DbError> {
    let existing = context.state.db.call(|db| kuma::Existing::read(db)).await?;
    let mut planned = kuma::plan(&checks, &existing);
    let places: Vec<(String, u16)> = planned
        .iter()
        .filter_map(|one| one.outcome.as_ref().ok().and_then(Becomes::place))
        .collect();
    let looked = look_up_all(places.clone()).await;
    let forbidden: HashSet<(String, u16)> = places
        .into_iter()
        .filter(|(host, port)| {
            !matches!(
                looked.of(host, *port),
                Some(LookedUp::Fine | LookedUp::NotInTime)
            )
        })
        .collect();
    kuma::mark_forbidden(&mut planned, &forbidden);
    kuma::forget_secrets(&mut checks, &planned);
    Ok(Looked {
        checks,
        planned,
        forbidden,
        not_checked: looked.not_in_time(),
    })
}

/// What Kuma's checks become, for a yes.
async fn review(who: &AdminSession, context: &Context, checks: Vec<KumaCheck>) -> Response {
    let ui = Ui::current();
    let Looked {
        checks,
        planned,
        forbidden,
        not_checked,
    } = match look(context, checks).await {
        Ok(looked) => looked,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let shown = planned.clone();
    let Some(ticket) = keep_waiting(Pending {
        account: who.account_id().get(),
        made: now(),
        checks,
        planned,
        forbidden,
    }) else {
        return server_error(crate::auth::AuthError::Interrupted);
    };
    let two_step = matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)));
    let (coming, left_out): (Vec<&Planned>, Vec<&Planned>) =
        shown.iter().partition(|one| one.outcome.is_ok());
    let main = html! {
        p { a href=(ADMIN_UPTIME_IMPORT) { (ui.t(Text::KumaImportTitle)) } }
        h1 { (ui.t(Text::KumaReviewTitle)) }
        p { (ui.t(Text::KumaReviewIntro)) }
        @if not_checked > 0 {
            p { (ui.t(Text::ImportNotChecked { count: not_checked })) }
        }
        @if !two_step {
            (crate::web::ui::two_factor_gate(&ui, Text::KumaNeedsTwoStep))
        }
        section.card.part aria-labelledby="coming-heading" {
            h2 #coming-heading { (ui.t(Text::KumaComing { count: coming.len() })) }
            @if coming.is_empty() {
                p { (ui.t(Text::KumaNothingComing)) }
            } @else {
                p { (ui.t(Text::KumaAppsGoWhere)) }
                ul {
                    @for one in &coming {
                        li {
                            strong { (one.kuma_name) }
                            (ui.t(Text::ChoiceSeparator))
                            @if let Ok(becomes) = &one.outcome { (becomes_markup(&ui, &one.kuma_name, becomes)) }
                            (notes_markup(&ui, &one.notes))
                        }
                    }
                }
            }
            @if !left_out.is_empty() {
                (crate::web::ui::not_read("left-out-heading", &ui.t(Text::KumaLeftOutHeading { count: left_out.len() }), None, html! {
                    @for one in &left_out {
                        li {
                            strong { (one.kuma_name) }
                            @if !one.machine.is_empty() { (' ') code { (one.machine) } }
                            (ui.t(Text::ChoiceSeparator))
                            @if let Err(why) = &one.outcome { (why_markup(&ui, why)) }
                        }
                    }
                }))
            }
        }
        // Here, as the same file again may bring nothing and have no last page.
        (stays_off_markup(&ui, &kuma::stays_off(&shown)))
        @if two_step && !coming.is_empty() {
            form method="post" action=(ADMIN_UPTIME_IMPORT_CONFIRM) {
                (hidden_field("ticket", &ticket))
                (submit_button(&ui, Text::KumaConfirmButton))
            }
        }
    };
    page(&ui, Text::KumaReviewTitle, false, main)
}

fn becomes_markup(ui: &Ui, kuma_name: &str, becomes: &Becomes) -> Markup {
    match becomes {
        Becomes::App {
            name,
            monitor,
            page,
            ..
        } => html! {
            @if name != kuma_name { strong { (name) } (ui.t(Text::ChoiceSeparator)) }
            @match page {
                None => { (ui.t(Text::KumaBecomesApp)) (' ') code { (monitor) } }
                Some((path, word)) => {
                    (ui.t(Text::KumaBecomesAppPage)) (' ') code { (path) }
                    @if let Some(word) = word {
                        (' ') (ui.t(Text::KumaBecomesWord)) (' ') code { (word) }
                    }
                }
            }
        },
        Becomes::Check { name, probe } => html! {
            @if name != kuma_name { strong { (name) } (ui.t(Text::ChoiceSeparator)) }
            @match probe {
                Probe::Tcp { .. } => { (ui.t(Text::KumaBecomesTcp)) (' ') code { (probe.address()) } }
                Probe::Dns { host, port, name, record, .. } => {
                    (ui.t(Text::KumaBecomesDns)) (' ') code { (host) ":" (port) } (' ') code { (name) } (' ') code { (record.key()) }
                }
                Probe::Database { .. } => { code { (probe.address()) } }
                Probe::Ping { host } => { (ui.t(Text::KumaBecomesPing)) (' ') code { (host) } }
            }
        },
    }
}

fn notes_markup(ui: &Ui, notes: &[Note]) -> Markup {
    html! {
        @if !notes.is_empty() {
            ul {
                @for note in notes {
                    li { (note_markup(ui, note)) }
                }
            }
        }
    }
}

fn note_markup(ui: &Ui, note: &Note) -> Markup {
    match note {
        Note::Shortened => html! { (ui.t(Text::KumaNoteShortened)) },
        Note::Renamed(name) => html! { (ui.t(Text::KumaNoteRenamed)) (' ') strong { (name) } },
        Note::Every { seconds, minutes } => html! {
            (ui.t(Text::KumaNoteEvery { seconds: *seconds, minutes: *minutes }))
        },
        Note::RetriesCapped => html! {
            (ui.t(Text::KumaNoteRetriesCapped { most: crate::uptime::timing::MAX_RETRIES }))
        },
        Note::RetryPace => html! { (ui.t(Text::KumaNoteRetryPace)) },
        Note::WordRules => html! { (ui.t(Text::KumaNoteWordRules)) },
        Note::AnyCertificate => html! { (ui.t(Text::KumaNoteAnyCertificate)) },
        Note::CodesDropped => html! { (ui.t(Text::KumaNoteCodesDropped)) },
        Note::SharedWith(name) => html! { (ui.t(Text::KumaNoteShared)) (' ') strong { (name) } },
        Note::PublicResolver => html! { (ui.t(Text::KumaNotePublicResolver)) },
        Note::Paused => html! { (ui.t(Text::KumaNotePaused)) },
    }
}

pub(super) fn why_markup(ui: &Ui, why: &Why) -> Markup {
    match why {
        Why::Push => html! { (ui.t(Text::KumaWhyPush)) },
        Why::Docker => html! { (ui.t(Text::KumaWhyDocker)) },
        Why::Kind(kind) => html! { (ui.t(Text::KumaWhyKind)) (' ') code { (kind) } },
        Why::Login => html! { (ui.t(Text::KumaWhyLogin)) },
        Why::Extras => html! { (ui.t(Text::KumaWhyExtras)) },
        Why::SecretInAddress => html! { (ui.t(Text::KumaWhySecret)) },
        Why::Inverted => html! { (ui.t(Text::KumaWhyInverted)) },
        Why::Word => html! { (ui.t(Text::KumaWhyWord)) },
        Why::Page => html! { (ui.t(Text::KumaWhyPage)) },
        Why::Address => html! { (ui.t(Text::KumaWhyAddress)) },
        Why::NoName => html! { (ui.t(Text::KumaWhyNoName)) },
        Why::DnsType(kind) => html! { (ui.t(Text::KumaWhyDnsType)) (' ') code { (kind) } },
        Why::DnsConditions => html! { (ui.t(Text::KumaWhyDnsConditions)) },
        Why::AlreadyChecked(name) => html! { (ui.t(Text::KumaWhyAlready)) (' ') strong { (name) } },
        Why::CheckRemoved(gone) => {
            html! { (ui.t(Text::KumaWhyRemoved)) (' ') strong { (gone.name) } }
        }
        Why::SameAs(name) => html! { (ui.t(Text::KumaWhySameAs)) (' ') strong { (name) } },
        Why::TooMany => {
            html! { (ui.t(Text::KumaWhyTooMany { most: crate::uptime::probes::MOST })) }
        }
        Why::Forbidden => html! { (ui.t(Text::KumaWhyForbidden)) },
    }
}

/// The addresses an import left unchecked because their check is off, and
/// where to turn one on. Nothing when there are none.
pub(super) fn stays_off_markup(ui: &Ui, off: &[Removed]) -> Markup {
    html! {
        @if !off.is_empty() {
            (crate::web::ui::section(ui, "stays-off-heading", Text::ImportStaysOffHeading, Some(html! { (ui.t(Text::ImportStaysOffHint)) }), html! {
                ul {
                    @for one in off {
                        li { strong { (one.name) } (' ') code { (one.address) } }
                    }
                }
                p { a href=([ADMIN_MONITOR, "#monitor-removed"].concat()) { (ui.t(Text::ImportStaysOffLink)) } }
            }))
        }
    }
}

/// Gives the new apps icons, as the Homarr import does: the library's, by
/// their address and name, else the app's own favicon (only downloaded while
/// icon downloads are switched on). An app with neither, or not done in time,
/// is left without.
pub(super) async fn fetch_icons(
    who: &TwoStepAdminSession,
    context: &Context,
    apps: &[(i64, String, String)],
) -> usize {
    let who = who.as_admin();
    let mut given = 0;
    let Ok(on) = context.state.auth.icon_downloads_on().await else {
        return given;
    };
    let until = tokio::time::Instant::now() + ICONS;
    let asked: Vec<(Vec<String>, String)> = apps
        .iter()
        .map(|(_, name, address)| (crate::icons::names_for(address, name), address.clone()))
        .collect();
    let icons = context
        .state
        .icons
        .find_all(&who, &asked, on, until, now())
        .await;
    for ((id, _, _), icon) in apps.iter().zip(icons) {
        let Some(icon) = icon else {
            continue;
        };
        match context
            .dashboards()
            .set_board_app_icon(&who, *id, &icon)
            .await
        {
            Ok(true) => given += 1,
            Ok(false) => {}
            Err(error) => {
                crate::web::log_problem(&error);
                return given;
            }
        }
    }
    given
}

/// `POST /admin/uptime/import/confirm`: saves what was shown.
pub async fn confirm(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let Some(pending) = take_waiting(answer(&answers, "ticket"), who.account_id().get(), now())
    else {
        return redirect(&[ADMIN_UPTIME_IMPORT, "?notice=expired"].concat());
    };
    let made = match context
        .dashboards()
        .import_kuma(
            &who,
            pending.checks,
            pending.planned,
            pending.forbidden,
            context.from,
            now(),
        )
        .await
    {
        Ok(made) => made,
        Err(error) => return server_error(error),
    };
    let with_icons = fetch_icons(&who, &context, &made.apps).await;
    if !made.apps.is_empty() || !made.checks.is_empty() {
        let (apps, checks) = (made.apps.len(), made.checks.len());
        tell_admin_after(&context, who.account_id(), move |co_admin| {
            crate::auth::co_admin::said::uptime_import(co_admin, apps, checks)
        })
        .await;
    }
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::KumaDoneTitle)) }
        (notice(&ui, NoticeKind::Done, Text::KumaDone { apps: made.apps.len(), checks: made.checks.len() }))
        @if !made.apps.is_empty() && with_icons < made.apps.len() {
            p { (ui.t(Text::KumaDoneIcons { given: with_icons, of: made.apps.len() })) }
        }
        @if !made.refused_now.is_empty() {
            p { (ui.t(Text::KumaRefusedNow)) }
            ul { @for name in &made.refused_now { li { (name) } } }
        }
        (stays_off_markup(&ui, &made.stays_off))
        p { a href=(ADMIN_UPTIME) { (ui.t(Text::UptimeBackToChecks)) } }
    };
    page(&ui, Text::KumaDoneTitle, false, main)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn pending(account: i64, made: i64) -> Pending {
        Pending {
            account,
            made,
            checks: Vec::new(),
            planned: Vec::new(),
            forbidden: HashSet::new(),
        }
    }

    #[test]
    fn a_ticket_is_its_accounts_once_and_in_time() {
        let ticket = keep_waiting(pending(9_001, 100)).unwrap();
        // Another account can't take it.
        assert!(take_waiting(&ticket, 9_002, 101).is_none());
        assert!(take_waiting(&ticket, 9_001, 101).is_some());
        // Used once.
        assert!(take_waiting(&ticket, 9_001, 102).is_none());
        let late = keep_waiting(pending(9_003, 100)).unwrap();
        assert!(
            take_waiting(&late, 9_003, 100 + WAIT_SECONDS).is_none(),
            "expired"
        );
    }
}
