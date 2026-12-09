//! Settings → Dashboards → Import from Homepage, Homarr or Organizr (step
//! 42, `f72`; step 45f, `f141`): upload Homepage's `services.yaml`, Homarr's
//! apps or board, or Organizr's tabs, review the apps found, tick the ones to
//! add (all are, to start with), and add them as app tiles under a heading per
//! group. Nothing is saved before Confirm; the file itself is never kept.
//! What was read waits in memory (never on disk) under a one-time ticket, for
//! its admin only, for 30 minutes. No script is needed: Tick all and Untick
//! all are ordinary form buttons, after "Add ticked apps", so pressing Enter
//! in the list adds what is ticked.
//!
//! The addresses are looked up while the file is read (#296), so Confirm
//! waits for no name server: it saves everything in one transaction, or
//! nothing, and answers with a page saying what happened
//! ([`super::admin_homepage_done`]).

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use axum::response::Response;
use maud::html;

use crate::access::Access;
use crate::auth::{AdminSession, Rank};
use crate::dashboards::check::{LookUps, look_up_all};
use crate::dashboards::{
    Dashboard, DashboardId, ImportInto, ImportRefused, ImportTile, TileAccess, TileForm, TileKind,
    TileRefused, places_to_look_up, vetted,
};
use crate::homepage::{self, Found, Refused, Skipped, Source, homarr_db};
use crate::web::pages::admin_homepage_done as done;
use crate::web::pages::common::{
    ADMIN_DASHBOARDS, ADMIN_HOMEPAGE_IMPORT, ADMIN_HOMEPAGE_IMPORT_CONFIRM,
    ADMIN_HOMEPAGE_IMPORT_TICK, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    FileField, NoticeKind, Ui, file_field, hidden_field, notice, page, submit_button,
};
use crate::web::{Context, PostedList, Uploaded, now};

/// A read file: what was found in it, and where its addresses lead.
struct Listing {
    source: Source,
    found: Vec<Found>,
    looked: LookUps,
    /// For each app, the library icon matched to it and already kept.
    icons: Vec<Option<String>>,
    /// Icons were not looked for: downloading them is switched off in General.
    icons_off: bool,
}

/// A read file waiting for Confirm.
struct Pending {
    account: i64,
    made: i64,
    listing: Arc<Listing>,
}

/// Read files waiting, by ticket. Few and short-lived.
static WAITING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(Mutex::default);
const WAIT_SECONDS: i64 = 30 * 60;
const MOST_WAITING: usize = 20;

fn keep_waiting(account: i64, listing: Arc<Listing>, at: i64) -> Option<String> {
    let ticket = crate::auth::random_bytes::<16>()
        .ok()
        .map(|bytes| crate::auth::hex(&bytes))?;
    let mut waiting = WAITING.lock().ok()?;
    waiting.retain(|_, pending| at - pending.made < WAIT_SECONDS);
    if waiting.len() >= MOST_WAITING {
        let oldest = waiting
            .iter()
            .min_by_key(|(_, pending)| pending.made)
            .map(|(ticket, _)| ticket.clone())?;
        waiting.remove(&oldest);
    }
    waiting.insert(
        ticket.clone(),
        Pending {
            account,
            made: at,
            listing,
        },
    );
    Some(ticket)
}

/// Whether a waiting file is this admin's and not too old.
fn usable(pending: &Pending, account: i64, at: i64) -> bool {
    pending.account == account && at - pending.made < WAIT_SECONDS
}

/// Looks at a waiting file without using it up, if it is [`usable`].
fn peek_waiting(ticket: &str, account: i64, at: i64) -> Option<Arc<Listing>> {
    let waiting = WAITING.lock().ok()?;
    let pending = waiting.get(ticket)?;
    usable(pending, account, at).then(|| Arc::clone(&pending.listing))
}

/// Takes a waiting file (once), if it is [`usable`]. Anyone else's try
/// leaves it where it is.
fn take_waiting(ticket: &str, account: i64, at: i64) -> Option<Arc<Listing>> {
    let mut waiting = WAITING.lock().ok()?;
    if !usable(waiting.get(ticket)?, account, at) {
        return None;
    }
    waiting.remove(ticket).map(|pending| pending.listing)
}

/// The found list's title, and the new dashboard's choice and name.
fn source_texts(source: Source) -> (Text, Text, Text) {
    match source {
        Source::Homepage => (
            Text::HomepageFoundTitle,
            Text::HomepageNewDashboard,
            Text::HomepageNewDashboardName,
        ),
        Source::Homarr => (
            Text::HomarrFoundTitle,
            Text::HomarrNewDashboard,
            Text::HomarrNewDashboardName,
        ),
        Source::Organizr => (
            Text::OrganizrFoundTitle,
            Text::OrganizrNewDashboard,
            Text::OrganizrNewDashboardName,
        ),
    }
}

fn upload_page(ui: &Ui, problem: Option<Text>, message: Option<Text>) -> Response {
    let main = html! {
        p { a href=(ADMIN_DASHBOARDS) { (ui.t(Text::DashboardsTitle)) } }
        h1 { (ui.t(Text::HomepageImportTitle)) }
        @if let Some(message) = message {
            (notice(ui, NoticeKind::Important, message))
        }
        p { (ui.t(Text::HomepageImportLead)) }
        (crate::web::ui::how(ui, html! { (ui.t(Text::HomepageImportIntro)) }))
        form method="post" action=(ADMIN_HOMEPAGE_IMPORT) enctype="multipart/form-data" novalidate {
            (file_field(ui, &FileField {
                name: "services",
                label: Text::HomepageFileLabel,
                hint: Some(Text::HomepageFileHint),
                problem,
                accept: ".yaml,.yml,.json,.sqlite,text/yaml,application/json",
            }))
            (submit_button(ui, Text::HomepageReadButton))
        }
    };
    page(ui, Text::HomepageImportTitle, problem.is_some(), main)
}

/// `GET /admin/dashboards/import`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("expired") => Some(Text::HomepageExpired),
        Some("none_kept") => Some(Text::HomepageNoneKept),
        _ => None,
    };
    upload_page(&Ui::current(), None, message)
}

pub(super) fn skipped_text(skipped: Skipped) -> Text {
    match skipped {
        Skipped::NoLink => Text::HomepageSkippedNoLink,
        Skipped::LinkRefused => Text::HomepageSkippedRefused,
        Skipped::Variable => Text::HomepageSkippedVariable,
        Skipped::Password => Text::HomepageSkippedPassword,
        Skipped::Key => Text::HomepageSkippedKey,
    }
}

/// Who will see an app's tile, in the table.
fn access_text(access: &TileAccess) -> Text {
    match access {
        TileAccess::Same | TileAccess::Narrower(Access::Everyone) => Text::TileSameChoice,
        TileAccess::Narrower(Access::SignedIn) => Text::AccessSignedInChoice,
        TileAccess::Narrower(Access::RankAndAbove(Rank::PowerUser)) => Text::AccessPowerUsersChoice,
        TileAccess::Narrower(Access::RankAndAbove(Rank::SuperUser)) => Text::AccessSuperUsersChoice,
        TileAccess::Narrower(Access::Groups(_)) => Text::AccessGroupsChoice,
        TileAccess::Narrower(Access::RankAndAbove(_) | Access::Admins) => Text::AccessAdminsChoice,
    }
}

/// The tile one app of the file becomes.
fn tile_form(item: &Found) -> TileForm {
    TileForm {
        kind: TileKind::App,
        title: item.name.clone(),
        address: item.href.clone(),
        body: String::new(),
        width: 1,
        height: 1,
        // Organizr's limit on who sees a tab, kept.
        access: item.access.clone(),
        widget: None,
        machine: None,
    }
}

/// The note a group becomes, above its apps.
fn heading_form(group: &str) -> TileForm {
    TileForm {
        kind: TileKind::Note,
        title: group.to_string(),
        address: String::new(),
        body: String::new(),
        width: 4,
        height: 1,
        access: TileAccess::Same,
        widget: None,
        machine: None,
    }
}

/// What the list can offer for one app of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Skipped(Skipped),
    /// Its address is one Bottleship never connects to.
    Forbidden,
    /// It can be ticked. `unchecked`: its name wasn't looked up in time.
    Offered {
        unchecked: bool,
    },
}

fn row(item: &Found, looked: &LookUps) -> Row {
    if let Some(skipped) = item.skipped {
        return Row::Skipped(skipped);
    }
    match vetted(&tile_form(item), looked) {
        Ok(tile) => Row::Offered {
            unchecked: tile.unchecked(),
        },
        Err(refused) if refused.contains(&TileRefused::AddressForbidden) => Row::Forbidden,
        // Anything else wrong with it is said on the result page.
        Err(_) => Row::Offered { unchecked: false },
    }
}

/// The rows that can be ticked.
/// The apps that have a matched icon: all of them start ticked.
fn matched_icons(listing: &Listing) -> BTreeSet<usize> {
    listing
        .icons
        .iter()
        .enumerate()
        .filter(|(_, icon)| icon.is_some())
        .map(|(index, _)| index)
        .collect()
}

fn offered(listing: &Listing) -> BTreeSet<usize> {
    listing
        .found
        .iter()
        .enumerate()
        .filter(|(_, item)| matches!(row(item, &listing.looked), Row::Offered { .. }))
        .map(|(index, _)| index)
        .collect()
}

/// Why an app of the file isn't added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum NotAdded {
    LeftOut,
    Skipped(Skipped),
    Forbidden,
    /// The tile checks' own reasons.
    Refused(Vec<TileRefused>),
}

/// A confirmed list, sorted into what to save and what to tell the admin.
#[derive(Default)]
pub(super) struct Sorted<'a> {
    pub tiles: Vec<ImportTile>,
    /// Apps not added, each with why.
    pub not_added: Vec<(&'a str, NotAdded)>,
    /// Groups whose heading is refused: their apps go in without one.
    pub headings: Vec<(&'a str, Vec<TileRefused>)>,
    /// Apps going in whose name wasn't looked up in time.
    pub unchecked: Vec<&'a str>,
}

fn sort_rows<'a>(
    listing: &'a Listing,
    ticked: &BTreeSet<usize>,
    icons_ticked: &BTreeSet<usize>,
) -> Sorted<'a> {
    let mut sorted = Sorted::default();
    for (index, item) in listing.found.iter().enumerate() {
        let name = item.name.as_str();
        let why = match row(item, &listing.looked) {
            Row::Skipped(skipped) => NotAdded::Skipped(skipped),
            Row::Forbidden => NotAdded::Forbidden,
            Row::Offered { .. } if !ticked.contains(&index) => NotAdded::LeftOut,
            Row::Offered { .. } => match vetted(&tile_form(item), &listing.looked) {
                Err(refused) => NotAdded::Refused(refused),
                Ok(tile) => {
                    let group = item.group.as_str();
                    // Apps with no group go in without a heading.
                    let heading = match (!group.is_empty())
                        .then(|| vetted(&heading_form(group), &listing.looked))
                    {
                        None => None,
                        Some(Ok(heading)) => Some(heading),
                        Some(Err(refused)) => {
                            if !sorted.headings.iter().any(|(named, _)| *named == group) {
                                sorted.headings.push((group, refused));
                            }
                            None
                        }
                    };
                    if tile.unchecked() {
                        sorted.unchecked.push(name);
                    }
                    let icon = listing.icons[index]
                        .as_ref()
                        .filter(|_| icons_ticked.contains(&index))
                        .map(|slug| crate::sidebar::Icon::Selfhst(slug.clone()).word());
                    sorted.tiles.push(ImportTile {
                        heading,
                        tile,
                        icon,
                    });
                    continue;
                }
            },
        };
        sorted.not_added.push((name, why));
    }
    sorted
}

/// How long matching icons may take, all together. One that isn't in time is
/// left without, like one that isn't found.
const ICON_MATCHING: Duration = Duration::from_secs(45);

/// Finds each importable app's icon in the library, by the name its file gave
/// (or the app's own name), and keeps it the way an admin's pick does, so it
/// can be shown. Nothing from the file's own addresses is fetched. Returns the
/// matches and whether downloading is switched off (then nothing is looked for).
async fn match_icons(
    who: &AdminSession,
    context: &Context,
    found: &[Found],
) -> (Vec<Option<String>>, bool) {
    let mut matched: Vec<Option<String>> = vec![None; found.len()];
    let Ok(on) = context.state.auth.icon_downloads_on().await else {
        return (matched, false);
    };
    if !on {
        return (matched, true);
    }
    let until = tokio::time::Instant::now() + ICON_MATCHING;
    let mut by_names: HashMap<Vec<String>, Option<String>> = HashMap::new();
    for (index, item) in found.iter().enumerate() {
        if item.skipped.is_some() {
            continue;
        }
        let names = crate::icons::names_for(&item.icon, &item.name);
        if names.is_empty() {
            continue;
        }
        if let Some(kept) = by_names.get(&names) {
            matched[index].clone_from(kept);
            continue;
        }
        let mut kept = None;
        for name in &names {
            let picking = context.state.icons.pick(who, name, on, now());
            match tokio::time::timeout_at(until, picking).await {
                Ok(Ok(Ok(()))) => {
                    kept = Some(name.clone());
                    break;
                }
                Ok(_) => {}
                Err(_) => return (matched, false),
            }
        }
        matched[index].clone_from(&kept);
        by_names.insert(names, kept);
    }
    (matched, false)
}

/// `POST /admin/dashboards/import`: reads the file, looks its addresses up
/// and shows what it found. Nothing is saved.
pub async fn read(who: AdminSession, uploaded: Uploaded) -> Response {
    let ui = Ui::current();
    let Uploaded {
        context,
        file,
        too_big,
        ..
    } = uploaded;
    let found = match (file, too_big) {
        (_, true) => Err(Refused::TooBig),
        (None, false) => return upload_page(&ui, Some(Text::HomepageNoFile), None),
        (Some(file), false) if homarr_db::looks_like_sqlite(&file.bytes) => {
            return match super::admin_homarr::read(&who, &context, file.bytes).await {
                Ok(response) => response,
                Err(problem) => upload_page(&ui, Some(problem), None),
            };
        }
        (Some(file), false) => {
            // Parsing is CPU work: off the request threads.
            match tokio::task::spawn_blocking(move || homepage::read_any(&file.bytes)).await {
                Ok(found) => found,
                Err(_) => return server_error(crate::auth::AuthError::Interrupted),
            }
        }
    };
    let (source, found) = match found {
        Ok(found) => found,
        Err(refused) => {
            let text = match refused {
                Refused::TooBig => Text::HomepageTooBig,
                Refused::NotYaml => Text::HomepageNotYaml,
                Refused::NotServices => Text::HomepageNotServices,
                Refused::Aliases => Text::HomepageAliases,
                Refused::TooDeep => Text::HomepageTooDeep,
            };
            return upload_page(&ui, Some(text), None);
        }
    };
    let places = found
        .iter()
        .filter(|item| item.skipped.is_none())
        .flat_map(|item| places_to_look_up(&tile_form(item)))
        .collect();
    let looked = look_up_all(places).await;
    let (icons, icons_off) = match_icons(&who, &context, &found).await;
    let listing = Arc::new(Listing {
        source,
        found,
        looked,
        icons,
        icons_off,
    });
    let dashboards = match context.dashboards().all(&who).await {
        Ok(dashboards) => dashboards,
        Err(error) => return server_error(error),
    };
    let account = who.account_id().get();
    let Some(ticket) = keep_waiting(account, Arc::clone(&listing), now()) else {
        return server_error(crate::auth::AuthError::Interrupted);
    };
    let review = Review {
        ticket: &ticket,
        listing: &listing,
        dashboards: &dashboards,
        ticked: &offered(&listing),
        icons_ticked: &matched_icons(&listing),
        chosen: "new",
        notice: None,
    };
    review_page(&ui, &review)
}

/// Which boxes are ticked: the apps to add, and the apps whose matched icon is used.
#[derive(Clone, Copy)]
struct Ticks<'a> {
    apps: &'a BTreeSet<usize>,
    icons: &'a BTreeSet<usize>,
}

/// The list of apps found, as it is shown to be ticked.
struct Review<'a> {
    ticket: &'a str,
    listing: &'a Listing,
    dashboards: &'a [Dashboard],
    ticked: &'a BTreeSet<usize>,
    /// The apps whose matched icon is to be used.
    icons_ticked: &'a BTreeSet<usize>,
    /// The dashboard chosen: "new" or a number.
    chosen: &'a str,
    /// A problem to fix (important), or that ticking worked (done).
    notice: Option<(NoticeKind, Text)>,
}

fn review_page(ui: &Ui, review: &Review<'_>) -> Response {
    let Review {
        ticket,
        listing,
        dashboards,
        ticked,
        icons_ticked,
        chosen,
        notice: said,
    } = *review;
    let has_problems = matches!(said, Some((NoticeKind::Important, _)));
    let (title, new_dashboard, _) = source_texts(listing.source);
    let rows: Vec<(&Found, Row)> = listing
        .found
        .iter()
        .map(|item| (item, row(item, &listing.looked)))
        .collect();
    let usable = rows
        .iter()
        .any(|(_, row)| matches!(row, Row::Offered { .. }));
    let forbidden = rows.iter().any(|(_, row)| *row == Row::Forbidden);
    let main = html! {
        p { a href=(ADMIN_HOMEPAGE_IMPORT) { (ui.t(Text::HomepageImportTitle)) } }
        h1 #found-heading { (ui.t(title)) }
        @if let Some((kind, words)) = said {
            (notice(ui, kind, words))
        }
        p { (ui.t(Text::HomepageFoundIntro)) }
        form method="post" action=(ADMIN_HOMEPAGE_IMPORT_CONFIRM) {
            (hidden_field("ticket", ticket))
            @if usable {
                div.field {
                    label.label for="dashboard" { (ui.t(Text::HomepageDashboardLabel)) }
                    select.text-input #dashboard name="dashboard" {
                        option value="new" { (ui.t(new_dashboard)) }
                        @for dashboard in dashboards {
                            @let id = dashboard.id.get().to_string();
                            option value=(id) selected[id == chosen] { (dashboard.name) }
                        }
                    }
                }
            }
            @if usable {
                // The first submit button of the form: what Enter presses.
                p {
                    (submit_button(ui, Text::HomepageConfirmButton))
                    (' ')
                    button.button.button-secondary type="submit"
                        formaction=(ADMIN_HOMEPAGE_IMPORT_TICK) name="tick" value="all" {
                        (ui.t(Text::HomepageTickAll))
                    }
                    (' ')
                    button.button.button-secondary type="submit"
                        formaction=(ADMIN_HOMEPAGE_IMPORT_TICK) name="tick" value="none" {
                        (ui.t(Text::HomepageUntickAll))
                    }
                }
            }
            (crate::web::pages::admin::table_box("found-heading", html! {
                table.import-preview {
                    thead { tr {
                        th scope="col" { (ui.t(Text::HomepageAddColumn)) }
                        th scope="col" { (ui.t(Text::HomepageGroupColumn)) }
                        th scope="col" { (ui.t(Text::HomepageNameColumn)) }
                        th scope="col" { (ui.t(Text::HomepageLinkColumn)) }
                        th scope="col" { (ui.t(Text::HomepageIconColumn)) }
                        th scope="col" { (ui.t(Text::HomepageAccessColumn)) }
                    } }
                    tbody {
                        @for (index, (item, row)) in rows.iter().enumerate() {
                            tr {
                                td {
                                    @match row {
                                        Row::Offered { unchecked } => {
                                            @let id = ["add-", &index.to_string()].concat();
                                            @let hint = ["unchecked-", &index.to_string()].concat();
                                            input type="checkbox" id=(id) name="add" value=(index)
                                                checked[ticked.contains(&index)]
                                                aria-describedby=[unchecked.then_some(&hint)];
                                            label.visually-hidden for=(id) { (ui.t(Text::HomepageAddLabel)) (' ') (item.name) }
                                            @if *unchecked {
                                                p.hint id=(hint) { (ui.t(Text::HomepageNotCheckedHint)) }
                                            }
                                        }
                                        Row::Skipped(skipped) => (ui.t(skipped_text(*skipped))),
                                        Row::Forbidden => (ui.t(Text::HomepageSkippedForbidden)),
                                    }
                                }
                                td { (item.group) }
                                th scope="row" { (item.name) }
                                td { code { (item.href) } }
                                td {
                                    @match (&listing.icons[index], row) {
                                        (Some(slug), Row::Offered { .. }) => {
                                            @let id = ["icon-", &index.to_string()].concat();
                                            img.item-icon src=(format!("/icon/selfhst/{slug}")) alt="" width="32" height="32";
                                            input type="checkbox" id=(id) name="icon" value=(index)
                                                checked[icons_ticked.contains(&index)];
                                            label.visually-hidden for=(id) { (ui.t(Text::HomepageUseIconLabel)) (' ') (item.name) }
                                            (' ') span.hint { (slug) }
                                        }
                                        _ => (item.icon),
                                    }
                                }
                                td { (ui.t(access_text(&item.access))) }
                            }
                        }
                    }
                }
            }))
            @if usable {
                @if listing.icons_off {
                    p.hint { (ui.t(Text::HomepageIconsOffNote)) }
                } @else if listing.icons.iter().any(Option::is_some) {
                    p.hint { (ui.t(Text::HomepageIconsMatchedNote)) }
                }
                (submit_button(ui, Text::HomepageConfirmButton))
            } @else if forbidden {
                (notice(ui, NoticeKind::Important, Text::HomepageNothingCanBeAdded))
            } @else {
                (notice(ui, NoticeKind::Important, Text::HomepageNothingUsable))
            }
        }
    };
    page(ui, title, has_problems, main)
}

fn expired() -> Response {
    redirect(&[ADMIN_HOMEPAGE_IMPORT, "?notice=expired"].concat())
}

/// The waiting list again, with these ticked and this dashboard chosen.
async fn show_again(
    who: &AdminSession,
    context: &Context,
    ticket: &str,
    listing: &Listing,
    ticks: Ticks<'_>,
    chosen: &str,
    said: Option<(NoticeKind, Text)>,
) -> Response {
    let dashboards = match context.dashboards().all(who).await {
        Ok(dashboards) => dashboards,
        Err(error) => return server_error(error),
    };
    let review = Review {
        ticket,
        listing,
        dashboards: &dashboards,
        ticked: ticks.apps,
        icons_ticked: ticks.icons,
        chosen,
        notice: said,
    };
    review_page(&Ui::current(), &review)
}

/// `POST /admin/dashboards/import/tick`: the list again with every app
/// ticked, or none. Saves nothing and keeps the ticket.
pub async fn tick(who: AdminSession, posted: PostedList) -> Response {
    let PostedList { context, answers } = posted;
    let ticket = answer(&answers, "ticket");
    let Some(listing) = peek_waiting(ticket, who.account_id().get(), now()) else {
        return expired();
    };
    let (ticked, words) = if answer(&answers, "tick") == "all" {
        (offered(&listing), Text::HomepageAllTicked)
    } else {
        (BTreeSet::new(), Text::HomepageAllUnticked)
    };
    // Ticking or unticking the apps leaves the icon boxes as they were sent.
    let icons_ticked: BTreeSet<usize> = matched_icons(&listing)
        .intersection(
            &answers
                .all("icon")
                .filter_map(|index| index.parse::<usize>().ok())
                .collect(),
        )
        .copied()
        .collect();
    let chosen = answer(&answers, "dashboard");
    let said = Some((NoticeKind::Done, words));
    show_again(
        &who,
        &context,
        ticket,
        &listing,
        Ticks {
            apps: &ticked,
            icons: &icons_ticked,
        },
        chosen,
        said,
    )
    .await
}

/// `POST /admin/dashboards/import/confirm`: adds the ticked apps, each group
/// under a heading, through the same checks as adding tiles by hand, all in
/// one transaction, and says what happened. With nothing to do, the list is
/// shown again and the ticket kept; it is used up only by the save.
pub async fn confirm(who: AdminSession, posted: PostedList) -> Response {
    let PostedList { context, answers } = posted;
    let ui = Ui::current();
    let at = now();
    let account = who.account_id().get();
    let ticket = answer(&answers, "ticket");
    let Some(listing) = peek_waiting(ticket, account, at) else {
        return expired();
    };
    // Only boxes the list really has.
    let sent: BTreeSet<usize> = answers
        .all("add")
        .filter_map(|index| index.parse::<usize>().ok())
        .collect();
    let ticked: BTreeSet<usize> = offered(&listing).intersection(&sent).copied().collect();
    // Only icons the list really matched.
    let icons_sent: BTreeSet<usize> = answers
        .all("icon")
        .filter_map(|index| index.parse::<usize>().ok())
        .collect();
    let icons_ticked: BTreeSet<usize> = matched_icons(&listing)
        .intersection(&icons_sent)
        .copied()
        .collect();
    let chosen = answer(&answers, "dashboard");
    let into = match chosen {
        "new" => Some(ImportInto::New(
            ui.t(source_texts(listing.source).2).into_owned(),
        )),
        id => id
            .parse::<i64>()
            .ok()
            .map(|id| ImportInto::Existing(DashboardId::new(id))),
    };
    let into = match into {
        Some(into) if !ticked.is_empty() => into,
        into => {
            let problem = if into.is_some() {
                Text::HomepageNothingTicked
            } else {
                Text::HomepageChooseDashboard
            };
            let said = Some((NoticeKind::Important, problem));
            return show_again(
                &who,
                &context,
                ticket,
                &listing,
                Ticks {
                    apps: &ticked,
                    icons: &icons_ticked,
                },
                chosen,
                said,
            )
            .await;
        }
    };
    // Used up here, once: a second Confirm finds nothing.
    let Some(listing) = take_waiting(ticket, account, at) else {
        return expired();
    };
    let mut sorted = sort_rows(&listing, &ticked, &icons_ticked);
    let tiles = std::mem::take(&mut sorted.tiles);
    match context
        .dashboards()
        .import_tiles(&who, into, tiles, context.from, at)
        .await
    {
        Ok(Ok(made)) => done::result(&ui, &made, &sorted),
        Ok(Err(ImportRefused::DashboardGone)) => done::dashboard_gone(&ui),
        // The new dashboard's name is Bottleship's own, and only apps and
        // headings are handed over: neither should happen.
        Ok(Err(refused @ (ImportRefused::Name(_) | ImportRefused::NotImportable))) => {
            crate::web::log_problem(&refused);
            done::failed(&ui)
        }
        Err(error) => {
            crate::web::log_problem(&error);
            done::failed(&ui)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::dashboards::check::{look_up_all, look_up_all_unanswered};

    fn found(group: &str, name: &str, href: &str) -> Found {
        Found {
            group: group.to_string(),
            name: name.to_string(),
            href: href.to_string(),
            icon: String::new(),
            skipped: None,
            access: TileAccess::Same,
        }
    }

    #[tokio::test]
    async fn a_ticket_is_only_peeked_or_taken_by_its_admin_in_time() {
        let listing = Listing {
            source: Source::Homepage,
            found: Vec::new(),
            looked: look_up_all(Vec::new()).await,
            icons: Vec::new(),
            icons_off: false,
        };
        let ticket = keep_waiting(7, Arc::new(listing), 1_000).unwrap();
        let late = 1_000 + WAIT_SECONDS;
        for (account, at) in [(8, 1_000), (7, late)] {
            assert!(peek_waiting(&ticket, account, at).is_none());
            assert!(take_waiting(&ticket, account, at).is_none());
        }
        // None of those used it up.
        assert!(peek_waiting(&ticket, 7, late - 1).is_some());
        assert!(take_waiting(&ticket, 7, late - 1).is_some());
        assert!(peek_waiting(&ticket, 7, 1_000).is_none());
        assert!(take_waiting(&ticket, 7, 1_000).is_none());
    }

    #[tokio::test]
    async fn a_name_not_looked_up_in_time_is_offered_added_and_named() {
        let found = vec![
            found("media", "nas", "http://nas.lan"),
            found("media", "router", "http://192.168.1.1"),
            found("media", "cloud", "http://169.254.169.254/"),
        ];
        let places = found
            .iter()
            .flat_map(|item| places_to_look_up(&tile_form(item)))
            .collect();
        let listing = Listing {
            source: Source::Homepage,
            looked: look_up_all_unanswered(places).await,
            icons: vec![None; found.len()],
            icons_off: false,
            found,
        };
        let rows: Vec<Row> = listing
            .found
            .iter()
            .map(|item| row(item, &listing.looked))
            .collect();
        assert_eq!(
            rows,
            [
                Row::Offered { unchecked: true },
                Row::Offered { unchecked: false },
                Row::Forbidden
            ]
        );
        let sorted = sort_rows(&listing, &BTreeSet::from([0, 1, 2]), &BTreeSet::new());
        assert_eq!(sorted.tiles.len(), 2);
        assert_eq!(sorted.unchecked, ["nas"]);
        assert_eq!(sorted.not_added, [("cloud", NotAdded::Forbidden)]);
    }
    #[tokio::test]
    async fn a_matched_icon_goes_with_its_app_only_while_its_box_is_ticked() {
        let found = vec![
            found("media", "sonarr", "http://nas.lan"),
            found("media", "radarr", "http://nas.lan:7878"),
            found("media", "other", "http://nas.lan:9999"),
        ];
        let places = found
            .iter()
            .flat_map(|item| places_to_look_up(&tile_form(item)))
            .collect();
        let listing = Listing {
            source: Source::Homepage,
            looked: look_up_all_unanswered(places).await,
            icons: vec![Some("sonarr".into()), Some("radarr".into()), None],
            icons_off: false,
            found,
        };
        let all = BTreeSet::from([0, 1, 2]);
        assert_eq!(matched_icons(&listing), BTreeSet::from([0, 1]));
        let sorted = sort_rows(&listing, &all, &BTreeSet::from([0]));
        let icons: Vec<Option<String>> =
            sorted.tiles.iter().map(|tile| tile.icon.clone()).collect();
        assert_eq!(icons, [Some("selfhst:sonarr".to_string()), None, None]);
    }
}
