//! Settings → Server → Import (#481; steps 42, `f72`, and 45f, `f141`):
//! upload Homepage's `services.yaml`, Homarr's apps or board, or Organizr's
//! tabs, review the apps found, tick the ones to add (all are, to start
//! with), and add them to the menu as links (Organizr's default: its tabs are
//! a menu, not a dashboard) or to a dashboard as app tiles under a heading
//! per group. The same page says what isn't brought over. Nothing is saved before Confirm; the file
//! itself is never kept.
//! What was read waits in memory (never on disk) under a one-time ticket, for
//! its admin only, for 30 minutes. No script is needed: without one, Tick all and Untick
//! all are ordinary form buttons, after "Add ticked apps", so pressing Enter
//! in the list adds what is ticked.
//!
//! The addresses are looked up while the file is read (#296), so Confirm
//! waits for no name server: it saves everything in one transaction, or
//! nothing, and answers with a page saying what happened
//! ([`super::admin_homepage_done`]).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use axum::response::Response;
use ghostship_proto::app_files::App;
use maud::html;

use crate::access::Access;
use crate::auth::{AdminSession, Rank};
use crate::dashboards::check::{LookUps, look_up_all};
use crate::dashboards::{
    Dashboard, DashboardId, ImportInto, ImportRefused, ImportTile, TileAccess, TileForm, TileKind,
    TileRefused, places_to_look_up, vetted,
};
use crate::homepage::{self, Found, Refused, Skipped, Source, homarr_db};
use crate::icons::mdi::Symbol;
use crate::imports::words;
use crate::sidebar::{NewLink, Sidebar};
use crate::web::pages::admin_homepage_done as done;
use crate::web::pages::admin_import_host::OnHosts;
use crate::web::pages::common::{
    ADMIN_HOMEPAGE_IMPORT, ADMIN_HOMEPAGE_IMPORT_CONFIRM, ADMIN_HOMEPAGE_IMPORT_TICK, ADMIN_IMPORT,
    answer, redirect, server_error,
};
use crate::web::pages::waiting::Waiting;
use crate::web::text::Text;
use crate::web::ui::{
    FileField, NoticeKind, PageHead, Ui, file_field, hidden_field, notice, page, page_head,
    submit_button,
};
use crate::web::{Context, PostedList, Uploaded, now};

/// A read file: what was found in it, and where its addresses lead.
struct Listing {
    source: Source,
    found: Vec<Found>,
    looked: LookUps,
    /// For each app, the icon matched to it and already kept.
    icons: Vec<Option<Matched>>,
    /// Icons were not looked for: downloading them is switched off in General.
    icons_off: bool,
}

/// An icon matched to an app and already kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Matched {
    /// From the icon library, by its name.
    Library(String),
    /// The app's own favicon (#512), kept as an upload with this number.
    Favicon(i64),
    /// The built-in symbol the file names (`mdi-…`, #512), kept the same way.
    Symbol(i64),
}

impl Matched {
    pub(super) fn icon(&self) -> crate::sidebar::Icon {
        match self {
            Self::Library(slug) => crate::sidebar::Icon::Selfhst(slug.clone()),
            Self::Favicon(id) | Self::Symbol(id) => crate::sidebar::Icon::Upload(*id),
        }
    }
}

/// Read files waiting for Confirm.
static WAITING: Waiting<Listing> = Waiting::new();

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

/// The "Add them to" choice that adds the apps to the menu as links.
pub(super) const INTO_MENU: &str = "menu";

/// Where the review starts: Organizr's tabs are a menu, the others' apps a
/// dashboard.
fn first_choice(source: Source) -> &'static str {
    match source {
        Source::Organizr => INTO_MENU,
        Source::Homepage | Source::Homarr => "new",
    }
}

/// The "Import from" list: each choice's word, its name, and the app looked
/// for on the hosts. Choices of one part share its forms (`data-from` lists
/// them); the style sheet shows only the chosen one's part.
const FROM: [(&str, &str, Option<App>); 13] = [
    ("beszel", words::FROM_BESZEL, Some(App::Beszel)),
    ("caddy", words::FROM_CADDY, Some(App::Caddy)),
    ("dozzle", words::FROM_DOZZLE, Some(App::Dozzle)),
    ("homarr", words::FROM_HOMARR, Some(App::Homarr)),
    ("homelable", words::FROM_HOMELABLE, Some(App::Homelable)),
    ("homepage", words::FROM_HOMEPAGE, Some(App::Homepage)),
    ("jellyfin", words::FROM_JELLYFIN, None),
    ("organizr", words::FROM_ORGANIZR, None),
    ("plex", words::FROM_PLEX, None),
    ("portainer", words::FROM_PORTAINER, Some(App::Portainer)),
    ("scanopy", words::FROM_SCANOPY, None),
    ("traefik", words::TRAEFIK, None),
    ("uptime-kuma", words::FROM_KUMA, Some(App::UptimeKuma)),
];

/// The choice to start with: the one asked for, else the first app that runs
/// on a host, else the first of the list.
fn start_with(asked: Option<&str>, on_hosts: &OnHosts) -> &'static str {
    if let Some((word, ..)) = FROM.iter().find(|(word, ..)| asked == Some(*word)) {
        return word;
    }
    FROM.iter()
        .find(|(_, _, app)| app.is_some_and(|app| on_hosts.has(app)))
        .or(FROM.first())
        .map_or("", |(word, ..)| *word)
}

/// Settings → Server → Import: one list of apps, and what the chosen one
/// needs (mockup approved 2026-12-23).
/// Users are here and where they always were (Users, and Sign-in options),
/// on purpose: 2026-12-14.
async fn upload_page(
    ui: &Ui,
    who: &AdminSession,
    context: &Context,
    problem: Option<Text>,
    message: Option<Text>,
) -> Response {
    let users = super::admin_users::import_buttons(ui, who, context, true).await;
    let on_hosts = OnHosts::look(context).await;
    // A problem or a used-up list is about the apps' file.
    let asked = if problem.is_some() || message.is_some() {
        Some("homepage")
    } else {
        context.query.get("from")
    };
    let start = start_with(asked, &on_hosts);
    let main = html! {
        (page_head(ui, &ui.t(Text::ImportPageTitle), PageHead::lead(ui.t(Text::ImportPageLead))))
        @if let Some(message) = message {
            (notice(ui, NoticeKind::Important, message))
        }
        section.card.part.import-from {
            div.field {
                label.label for="import-from" { (words::FROM) }
                select #import-from autocomplete="off" {
                    @for (word, name, _) in FROM { option value=(word) selected[word == start] { (name) } }
                }
            }
            // Said before a file is chosen, not after it has gone up.
            @if !super::common::two_step(context) {
                div.import-piece data-from=(words::FROM_TWO_STEP) {
                    (crate::web::ui::two_factor_gate(ui, Text::ImportNeedsTwoStep))
                }
            }
            div.import-piece data-from="beszel" {
                (on_hosts.headed(ui, App::Beszel))
                @if on_hosts.has(App::Beszel) { h2 { (words::FROM_HERE) } }
                (super::admin_import_beszel::file_form(None))
            }
            (super::admin_imports::piece(ui, words::FROM_APPS, "import-apps", &ui.t(Text::ImportAppsHeading), html! { (ui.t(Text::HomepageImportIntro)) }, html! {
                p { (ui.t(Text::HomepageImportLead)) }
                @for (word, app) in [("homarr", App::Homarr), ("homepage", App::Homepage)] {
                    div data-from=(word) { (on_hosts.headed(ui, app)) }
                }
                form method="post" action=(ADMIN_HOMEPAGE_IMPORT) enctype="multipart/form-data" novalidate {
                    div.file-drop { (file_field(ui, &FileField {
                        name: "services",
                        label: Text::HomepageFileLabel,
                        hint: Some(Text::HomepageFileHint),
                        problem,
                        accept: ".yaml,.yml,.json,.sqlite,text/yaml,application/json",
                    })) }
                    (super::admin_import_known::button("services"))
                    (submit_button(ui, Text::HomepageReadButton))
                }
                h2 { (ui.t(Text::ImportNotBroughtHeading)) }
                p { (ui.t(Text::ImportNotBrought)) }
            }))
            (super::admin_import_caddy::piece(ui, super::admin_import_host::caddy_rows(context).await))
            (super::admin_import_caddy::traefik_piece(ui))
            div.import-piece data-from=(words::FROM_USERS) role="group" aria-labelledby="import-users" {
                h2 #import-users { (ui.t(Text::ImportUsersHeading)) }
                p { (ui.t(Text::ImportUsersLead)) }
                (users)
            }
            div.import-piece data-from="uptime-kuma" role="group" aria-labelledby="import-checks" {
                h2 #import-checks { (ui.t(Text::ImportChecksHeading)) }
                p { (ui.t(Text::ImportChecksLead)) }
                (on_hosts.headed(ui, App::UptimeKuma))
                a.button href=(crate::web::pages::common::ADMIN_UPTIME_IMPORT) { (ui.t(Text::KumaImportLink)) }
            }
            (super::admin_imports::parts(ui, &on_hosts))
        }
        script src=(crate::web::assets::IMPORT_KNOWN_SCRIPT_PATH) defer {}
    };
    page(ui, Text::ImportPageTitle, problem.is_some(), main)
}

/// `GET /admin/import`, and the old `GET /admin/dashboards/import`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("expired") => Some(Text::HomepageExpired),
        Some("none_kept") => Some(Text::HomepageNoneKept),
        _ => None,
    };
    upload_page(&Ui::current(), &who, &context, None, message).await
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
pub(super) fn tile_form(item: &Found) -> TileForm {
    TileForm {
        kind: TileKind::App,
        title: item.name.clone(),
        address: item.href.clone(),
        // Its one-line description (#528): shown under the name.
        body: item.description.clone(),
        width: 1,
        height: 1,
        // Organizr's limit on who sees a tab, kept.
        access: item.access.clone(),
        widget: None,
        machine: None,
    }
}

/// The heading a group becomes, above its apps: the whole row, no card
/// (#527; its size is the board's, so the width here is not used).
fn heading_form(group: &str) -> TileForm {
    TileForm {
        kind: TileKind::Heading,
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
    /// Apps the menu can't take as links (their name or address).
    pub not_menu: Vec<String>,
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
                    let matched = listing.icons[index].as_ref();
                    let wanted = icons_ticked.contains(&index);
                    sorted.tiles.push(ImportTile {
                        heading,
                        tile,
                        icon: matched
                            .filter(|_| wanted)
                            .map(|matched| matched.icon().word()),
                        letter: matched.is_some() && !wanted,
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
/// How many apps' favicons are asked for at the same time.
const FAVICONS_AT_ONCE: usize = 8;

/// Finds each importable app's icon in the library, by the name its file gave
/// (or the app's own name), and keeps it the way an admin's pick does, so it
/// can be shown. An app the library has no icon for gets the built-in symbol
/// its file names (`mdi-…`), or else its own favicon
/// (#512), asked for on that app's own address only, through the vetted fetch;
/// the file's other addresses are never fetched. Returns the matches and
/// whether downloading is switched off (then only built-in symbols are used).
pub(super) async fn match_icons(
    who: &AdminSession,
    context: &Context,
    found: &[Found],
) -> (Vec<Option<Matched>>, bool) {
    let mut matched: Vec<Option<Matched>> = vec![None; found.len()];
    let Ok(on) = context.state.auth.icon_downloads_on().await else {
        return (matched, false);
    };
    if !on {
        symbols(who, context, found, &mut matched).await;
        return (matched, true);
    }
    let until = tokio::time::Instant::now() + ICON_MATCHING;
    let mut by_names: HashMap<Vec<String>, Option<String>> = HashMap::new();
    let mut library: Vec<Option<String>> = vec![None; found.len()];
    for (index, item) in found.iter().enumerate() {
        if item.skipped.is_some() {
            continue;
        }
        let names = crate::icons::names_for(&item.icon, &item.name);
        if names.is_empty() {
            continue;
        }
        if let Some(kept) = by_names.get(&names) {
            library[index].clone_from(kept);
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
                Err(_) => {
                    symbols(who, context, found, &mut matched).await;
                    return (matched, false);
                }
            }
        }
        library[index].clone_from(&kept);
        by_names.insert(names, kept);
    }
    for (index, slug) in library.into_iter().enumerate() {
        matched[index] = slug.map(Matched::Library);
    }
    symbols(who, context, found, &mut matched).await;
    favicons(who, context, found, &mut matched, until).await;
    (matched, false)
}

/// Gives each app still without an icon the built-in symbol its file names,
/// if it names one. Nothing is downloaded. Each symbol is drawn once.
async fn symbols(
    who: &AdminSession,
    context: &Context,
    found: &[Found],
    matched: &mut [Option<Matched>],
) {
    let mut kept: HashMap<Symbol, Option<i64>> = HashMap::new();
    for (index, item) in found.iter().enumerate() {
        if matched[index].is_some() || item.skipped.is_some() {
            continue;
        }
        let Some(symbol) = Symbol::parse(&item.icon) else {
            continue;
        };
        let id = if let Some(had) = kept.get(&symbol) {
            *had
        } else {
            let icons = &context.state.icons;
            let drawn = icons.from_symbol(who, symbol.clone(), now()).await;
            let id = drawn.ok().flatten();
            kept.insert(symbol, id);
            id
        };
        matched[index] = id.map(Matched::Symbol);
    }
}

/// Gives each app still without an icon its own favicon, if it has one.
/// Several are asked at once; what isn't done by `until` is left without.
async fn favicons(
    who: &AdminSession,
    context: &Context,
    found: &[Found],
    matched: &mut [Option<Matched>],
    until: tokio::time::Instant,
) {
    let mut hrefs: Vec<String> = found
        .iter()
        .enumerate()
        .filter(|(index, item)| {
            matched[*index].is_none() && item.skipped.is_none() && item.href.starts_with("http")
        })
        .map(|(_, item)| item.href.clone())
        .collect();
    hrefs.sort();
    hrefs.dedup();
    let mut kept: HashMap<String, i64> = HashMap::new();
    for chunk in hrefs.chunks(FAVICONS_AT_ONCE) {
        let asking = chunk.iter().map(|href| async move {
            let got = context.state.icons.from_service(who, href, now()).await;
            (href.clone(), got.ok().and_then(Result::ok))
        });
        let Ok(done) = tokio::time::timeout_at(until, futures_util::future::join_all(asking)).await
        else {
            break;
        };
        kept.extend(done.into_iter().filter_map(|(href, id)| Some((href, id?))));
    }
    for (index, item) in found.iter().enumerate() {
        if matched[index].is_none()
            && let Some(id) = kept.get(&item.href)
        {
            matched[index] = Some(Matched::Favicon(*id));
        }
    }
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
        (None, false) => {
            return upload_page(&ui, &who, &context, Some(Text::HomepageNoFile), None).await;
        }
        (Some(file), false) if homarr_db::looks_like_sqlite(&file.bytes) => {
            return match super::admin_homarr::read(&who, &context, file.bytes).await {
                Ok(response) => response,
                Err(problem) => upload_page(&ui, &who, &context, Some(problem), None).await,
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
            return upload_page(&ui, &who, &context, Some(refused_text(refused)), None).await;
        }
    };
    review_found(&who, &context, source, found).await
}

fn refused_text(refused: Refused) -> Text {
    match refused {
        Refused::TooBig => Text::HomepageTooBig,
        Refused::NotYaml => Text::HomepageNotYaml,
        Refused::NotServices => Text::HomepageNotServices,
        Refused::Aliases => Text::HomepageAliases,
        Refused::TooDeep => Text::HomepageTooDeep,
    }
}

/// The same for a copy from the host the app runs on.
pub(super) async fn read_copy(
    who: &AdminSession,
    context: &Context,
    bytes: Vec<u8>,
) -> Result<Response, Text> {
    if homarr_db::looks_like_sqlite(&bytes) {
        return super::admin_homarr::read(who, context, bytes).await;
    }
    match tokio::task::spawn_blocking(move || homepage::read_any(&bytes)).await {
        Ok(Ok((source, found))) => Ok(review_found(who, context, source, found).await),
        Ok(Err(refused)) => Err(refused_text(refused)),
        Err(_) => Ok(server_error(crate::auth::AuthError::Interrupted)),
    }
}

/// The list of the apps found, with their addresses looked up and icons.
async fn review_found(
    who: &AdminSession,
    context: &Context,
    source: Source,
    found: Vec<Found>,
) -> Response {
    let ui = Ui::current();
    let places = found
        .iter()
        .filter(|item| item.skipped.is_none())
        .flat_map(|item| places_to_look_up(&tile_form(item)))
        .collect();
    let looked = look_up_all(places).await;
    let (icons, icons_off) = match_icons(who, context, &found).await;
    let listing = Arc::new(Listing {
        source,
        found,
        looked,
        icons,
        icons_off,
    });
    let dashboards = match context.dashboards().all(who).await {
        Ok(dashboards) => dashboards,
        Err(error) => return server_error(error),
    };
    let account = who.account_id().get();
    let Some(ticket) = WAITING.keep(account, Arc::clone(&listing), now()) else {
        return server_error(crate::auth::AuthError::Interrupted);
    };
    let review = Review {
        ticket: &ticket,
        listing: &listing,
        dashboards: &dashboards,
        ticked: &offered(&listing),
        icons_ticked: &matched_icons(&listing),
        chosen: first_choice(listing.source),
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
        p { a href=(ADMIN_IMPORT) { (ui.t(Text::ImportPageTitle)) } }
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
                        option value=(INTO_MENU) selected[chosen == INTO_MENU] { (ui.t(Text::ImportMenuChoice)) }
                        option value="new" selected[chosen == "new"] { (ui.t(new_dashboard)) }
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
                    // With scripts, "Select all" above the list does this.
                    noscript {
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
                                        (Some(matched), Row::Offered { .. }) => {
                                            @let id = ["icon-", &index.to_string()].concat();
                                            (crate::web::shell::item_icon(&matched.icon()))
                                            input type="checkbox" id=(id) name="icon" value=(index)
                                                data-select-all=(ui.t(Text::HomepageUseEveryIcon))
                                                checked[icons_ticked.contains(&index)];
                                            label.visually-hidden for=(id) { (ui.t(Text::HomepageUseIconLabel)) (' ') (item.name) }
                                            (' ')
                                            span.hint {
                                                @match matched {
                                                    Matched::Library(slug) => (slug),
                                                    Matched::Favicon(_) => (ui.t(Text::HomepageFaviconHint)),
                                                    Matched::Symbol(_) => (item.icon),
                                                }
                                            }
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
    redirect(&[ADMIN_IMPORT, "?notice=expired"].concat())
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
    let Some(listing) = WAITING.peek(ticket, who.account_id().get(), now()) else {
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
    let Some(listing) = WAITING.peek(ticket, account, at) else {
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
        INTO_MENU => Some(Target::Menu),
        "new" => Some(Target::Dashboard(ImportInto::New(
            ui.t(source_texts(listing.source).2).into_owned(),
        ))),
        id => id
            .parse::<i64>()
            .ok()
            .map(|id| Target::Dashboard(ImportInto::Existing(DashboardId::new(id)))),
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
    let Some(listing) = WAITING.take(ticket, account, at) else {
        return expired();
    };
    let mut sorted = sort_rows(&listing, &ticked, &icons_ticked);
    let into = match into {
        Target::Menu => return into_menu(&who, &context, &ui, sorted).await,
        Target::Dashboard(into) => into,
    };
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

/// Where Confirm adds the ticked apps.
enum Target {
    Menu,
    Dashboard(ImportInto),
}

/// A label the menu takes for an app's name: no invisible or control
/// characters, at most [`crate::sidebar::LABEL_MAX`] long. `None` if nothing
/// is left.
fn menu_label(name: &str) -> Option<String> {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !crate::announcements::is_invisible(*c))
        .collect();
    let label = crate::sidebar::shortened(&clean);
    crate::sidebar::label_ok(&label).then_some(label)
}

/// The menu's links for the sorted apps, in order. An app the menu can't
/// take (no usable name, or not an `http` or `https` address) moves to the
/// not-added list. Headings are a dashboard's; the menu keeps the order only.
fn menu_links(sorted: &mut Sorted<'_>) -> Vec<NewLink> {
    let tiles = std::mem::take(&mut sorted.tiles);
    sorted.headings.clear();
    let mut links = Vec::with_capacity(tiles.len());
    for ImportTile { tile, icon, .. } in tiles {
        let form = tile.form();
        let label = menu_label(&form.title);
        match label.filter(|_| crate::sidebar::link_ok(form.address.trim())) {
            Some(label) => links.push(NewLink {
                label,
                url: form.address.clone(),
                // "Whoever sees the dashboard" means anyone signed in here:
                // a visitor sees no menu.
                access: match &form.access {
                    TileAccess::Same => Access::SignedIn,
                    TileAccess::Narrower(access) => access.clone(),
                },
                icon,
            }),
            None => sorted.not_menu.push(form.title.clone()),
        }
    }
    links
}

/// Confirm's save into the menu: every link or none.
async fn into_menu(
    who: &AdminSession,
    context: &Context,
    ui: &Ui,
    mut sorted: Sorted<'_>,
) -> Response {
    let links = menu_links(&mut sorted);
    if links.is_empty() {
        return done::menu_result(ui, 0, &sorted);
    }
    match Sidebar::new(context.state.db.clone())
        .in_site(Ui::chosen_site())
        .add_links(who, links)
        .await
    {
        Ok(Ok(made)) => done::menu_result(ui, made.len(), &sorted),
        Ok(Err(crate::sidebar::Refused::TooManyLinks)) => done::menu_full(ui),
        Ok(Err(refused)) => {
            crate::web::log_problem(&format!("{refused:?}"));
            done::failed(ui)
        }
        Err(error) => {
            crate::web::log_problem(&error);
            done::failed(ui)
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
            description: String::new(),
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
        let ticket = WAITING.keep(7, Arc::new(listing), 1_000).unwrap();
        let late = 1_000 + crate::web::pages::waiting::SECONDS;
        for (account, at) in [(8, 1_000), (7, late)] {
            assert!(WAITING.peek(&ticket, account, at).is_none());
            assert!(WAITING.take(&ticket, account, at).is_none());
        }
        // None of those used it up.
        assert!(WAITING.peek(&ticket, 7, late - 1).is_some());
        assert!(WAITING.take(&ticket, 7, late - 1).is_some());
        assert!(WAITING.peek(&ticket, 7, 1_000).is_none());
        assert!(WAITING.take(&ticket, 7, 1_000).is_none());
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
    #[test]
    fn a_menu_label_drops_hidden_characters_and_is_shortened() {
        assert_eq!(menu_label("jelly\u{200b}fin"), Some("jellyfin".to_string()));
        let long = menu_label("averyveryverylongorganizrtabname").unwrap();
        assert_eq!(long.chars().count(), crate::sidebar::LABEL_MAX);
        assert!(long.ends_with('\u{2026}'));
        assert_eq!(menu_label("\u{200b}\u{7}"), None);
    }

    #[test]
    fn organizr_starts_on_the_menu_and_the_others_on_a_dashboard() {
        assert_eq!(first_choice(Source::Organizr), INTO_MENU);
        assert_eq!(first_choice(Source::Homepage), "new");
        assert_eq!(first_choice(Source::Homarr), "new");
    }

    #[tokio::test]
    async fn menu_links_keep_order_and_access_and_drop_headings() {
        let mut admins = found("media", "plex", "http://plex.lan:32400");
        admins.access = TileAccess::Narrower(Access::Admins);
        let found = vec![
            found("media", "jellyfin", "http://jellyfin.lan:8096"),
            admins,
            found("tools", "\u{200b}", "http://wiki.lan"),
        ];
        let places = found
            .iter()
            .flat_map(|item| places_to_look_up(&tile_form(item)))
            .collect();
        let listing = Listing {
            source: Source::Organizr,
            looked: look_up_all_unanswered(places).await,
            icons: vec![Some(Matched::Library("jellyfin".into())), None, None],
            icons_off: false,
            found,
        };
        let mut sorted = sort_rows(&listing, &BTreeSet::from([0, 1, 2]), &BTreeSet::from([0]));
        let links = menu_links(&mut sorted);
        let got: Vec<(&str, &str, &Access, Option<&str>)> = links
            .iter()
            .map(|link| {
                (
                    link.label.as_str(),
                    link.url.as_str(),
                    &link.access,
                    link.icon.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (
                    "jellyfin",
                    "http://jellyfin.lan:8096",
                    &Access::SignedIn,
                    Some("selfhst:jellyfin")
                ),
                ("plex", "http://plex.lan:32400", &Access::Admins, None),
            ]
        );
        // A name of only hidden characters: refused by the tile checks or by
        // the menu, either way listed as not added.
        assert_eq!(sorted.not_menu.len() + sorted.not_added.len(), 1);
        assert!(sorted.headings.is_empty());
        assert!(sorted.tiles.is_empty());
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
            icons: vec![
                Some(Matched::Library("sonarr".into())),
                Some(Matched::Library("radarr".into())),
                None,
            ],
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

    #[tokio::test]
    async fn an_apps_own_favicon_goes_in_as_an_upload_when_ticked() {
        let found = vec![found("media", "sonarr", "http://nas.lan")];
        let places = found
            .iter()
            .flat_map(|item| places_to_look_up(&tile_form(item)))
            .collect();
        let listing = Listing {
            source: Source::Homepage,
            looked: look_up_all_unanswered(places).await,
            icons: vec![Some(Matched::Favicon(7))],
            icons_off: false,
            found,
        };
        let all = BTreeSet::from([0]);
        assert_eq!(matched_icons(&listing), all);
        let ticked = sort_rows(&listing, &all, &all);
        assert_eq!(ticked.tiles[0].icon.as_deref(), Some("upload:7"));
        let unticked = sort_rows(&listing, &all, &BTreeSet::new());
        assert_eq!(unticked.tiles[0].icon, None);
        assert_eq!(Matched::Favicon(7).icon().word(), "upload:7");
        assert_eq!(Matched::Symbol(8).icon().word(), "upload:8");
    }
}
