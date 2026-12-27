//! Settings → Server → Import, "Your Caddyfile" (2026-12-17): the sites
//! of a Caddyfile as apps, in the menu or on a dashboard, then Bottleship's
//! sign-in in place of Organizr's. Reads the file on this server, an
//! uploaded one or pasted text; only addresses come out of it
//! ([`crate::caddy::bring`]). Nothing is saved before Add, and the file
//! itself is only ever changed by the Caddyfile editor, with its own
//! password question and comparison.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use axum::response::Response;
use maud::{Markup, html};

use crate::access::Access;
use crate::addresses::Looks;
use crate::apps::Brought;
use crate::auth::{Exposure, Rank, TwoStepAdminSession};
use crate::caddy::bring::{self, File, Refused, SignIn, Site};
use crate::dashboards::check::look_up_all;
use crate::dashboards::{
    Dashboard, DashboardId, ImportInto, ImportTile, TileAccess, places_to_look_up, vetted,
};
use crate::homepage::Found;
use crate::imports::words;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_homepage::{INTO_MENU, Matched, match_icons, tile_form};
use crate::web::pages::common::{
    ADMIN_CADDYFILE_PREVIEW, ADMIN_IMPORT, ADMIN_IMPORT_CADDY, ADMIN_IMPORT_CADDY_CONFIRM,
    ADMIN_IMPORT_CADDY_HERE, ADMIN_IMPORT_CADDY_TEXT, ADMIN_IMPORT_CADDY_TICK,
    ADMIN_IMPORT_TRAEFIK, ADMIN_SIDEBAR, TRAEFIK_SIDE, answer, is_owner, redirect, server_error,
};
use crate::web::pages::dashboards::dashboard_url;
use crate::web::pages::waiting::Waiting;
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted, PostedList, Uploaded, now};

pub const UPLOAD: usize = bring::MAX_BYTES + 16 * 1024;
/// Pasted text: a form sends most signs of a Caddyfile as three.
pub const TEXT_FORM: usize = 3 * bring::MAX_BYTES + 16 * 1024;
/// Two answers for each of [`bring::MAX_SITES`].
pub const LIST_FORM: usize = 64 * 1024;
/// A form keeps 64 answers, so no more are offered at once.
const MOST_SWITCHED: usize = 50;

/// Who may open an app: what the form sends.
const KEEP: &str = "keep";
const WHO: [(&str, &str); 4] = [
    ("signed_in", words::CADDY_WHO_SIGNED_IN),
    ("power", words::CADDY_WHO_POWER),
    ("super", words::CADDY_WHO_SUPER),
    ("admins", words::CADDY_WHO_ADMINS),
];

fn who_word(access: &Access) -> &'static str {
    match access {
        Access::SignedIn => "signed_in",
        Access::RankAndAbove(Rank::PowerUser) => "power",
        Access::RankAndAbove(Rank::SuperUser) => "super",
        _ => "admins",
    }
}

fn who_access(word: &str) -> Access {
    match word {
        "signed_in" => Access::SignedIn,
        "power" => Access::RankAndAbove(Rank::PowerUser),
        "super" => Access::RankAndAbove(Rank::SuperUser),
        _ => Access::Admins,
    }
}

/// Where a list comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum From {
    /// The Caddyfile on this server, which Bottleship may be able to change.
    Here,
    /// Another Caddyfile.
    File,
    /// A running Traefik.
    Traefik,
}

/// What was read, waiting for Add.
struct Listing {
    file: File,
    from: From,
    icons: Vec<Option<Matched>>,
    icons_off: bool,
    /// Apps an admin already said who may open, by address.
    had: HashMap<String, Access>,
    /// What each site's address looks like: a site's own main address is
    /// skipped, one that looks like it starts unticked.
    looks: Vec<Looks>,
}

static WAITING: Waiting<Listing> = Waiting::new();

fn back() -> Markup {
    html! { p { a href=(ADMIN_IMPORT) { (words::BACK) } } }
}

/// The part on the Import page.
pub(super) fn piece(ui: &Ui, on_hosts: Markup) -> Markup {
    super::admin_imports::piece(
        ui,
        "caddy",
        "import-caddy",
        words::CADDY,
        html! { (words::CADDY_HOW) },
        body(None, on_hosts),
    )
}

/// The same by itself, saying why a file can't be used.
fn part(ui: &Ui, problem: Option<&str>, on_hosts: Markup) -> Markup {
    part_titled(ui, words::CADDY, problem, on_hosts)
}

/// The same part near the top of Settings → Proxy, the page whose sites it
/// fills, so it is found there too (2026-12-17).
pub(super) fn on_proxy(ui: &Ui, on_hosts: Markup) -> Markup {
    part_titled(ui, words::CADDY_IMPORT, None, on_hosts)
}

/// "Import your Caddyfile" beside the Caddyfile editor: reads the file on this
/// server, as "Read the one on this server" does.
pub(super) fn here_button() -> Markup {
    html! {
        form method="post" action=(ADMIN_IMPORT_CADDY_HERE) {
            button.button type="submit" { (words::CADDY_IMPORT) }
        }
    }
}

/// `on_hosts`: Caddy found on paired hosts, read from there instead
/// ([`super::admin_import_host::caddy_rows`]).
fn part_titled(ui: &Ui, title: &str, problem: Option<&str>, on_hosts: Markup) -> Markup {
    crate::web::ui::section_explained(
        ui,
        "import-caddy",
        title,
        html! { (words::CADDY_HOW) },
        None,
        body(problem, on_hosts),
    )
}

fn body(problem: Option<&str>, on_hosts: Markup) -> Markup {
    let said = problem.map(|_| "import-caddy-problem");
    html! {
            p { (words::CADDY_LEAD) }
            @if let Some(problem) = problem {
                p.notice.notice-important #import-caddy-problem role="alert" { (problem) }
            }
            form method="post" action=(ADMIN_IMPORT_CADDY_HERE) {
                button.button type="submit" { (words::CADDY_HERE) }
            }
            (on_hosts)
            details open[problem.is_some()] {
                summary { (words::CADDY_OTHER) }
                form method="post" action=(ADMIN_IMPORT_CADDY) enctype="multipart/form-data" novalidate {
                    div.field.file-drop {
                        label.label for="import-caddy-file" { (words::CADDY_FILE) }
                        input.file-input #import-caddy-file type="file" name="file" autocomplete="off" aria-describedby=[said];
                    }
                    (super::admin_import_known::button("caddy"))
                    button.button.button-secondary type="submit" { (words::OPEN) }
                }
                form method="post" action=(ADMIN_IMPORT_CADDY_TEXT) novalidate {
                    div.field {
                        label.label for="import-caddy-text" { (words::CADDY_TEXT) }
                        textarea.text-input.config-edit #import-caddy-text name="text" rows="8" wrap="off"
                            spellcheck="false" autocomplete="off" aria-describedby=[said] {}
                    }
                    button.button.button-secondary type="submit" { (words::CADDY_TEXT_BUTTON) }
                }
            }
    }
}

fn refused(problem: &str) -> Response {
    let ui = Ui::current();
    let main = html! { (back()) h1 { (words::CADDY) } (part(&ui, Some(problem), html! {})) };
    page_titled(&ui, words::CADDY, true, main)
}

/// `POST /admin/import/caddyfile`: an uploaded file.
pub async fn upload(who: TwoStepAdminSession, uploaded: Uploaded) -> Response {
    if uploaded.too_big {
        return refused(words::CADDY_TOO_BIG);
    }
    let Some(file) = uploaded.file else {
        return refused(words::NO_FILE);
    };
    match String::from_utf8(file.bytes) {
        Ok(text) => read(&who, &uploaded.context, text, From::File).await,
        Err(_) => refused(words::CADDY_NOT_TEXT),
    }
}

/// `POST /admin/import/caddyfile/text`: pasted text.
pub async fn text(who: TwoStepAdminSession, posted: Posted) -> Response {
    let text = answer(&posted.answers, "text").to_string();
    read(&who, &posted.context, text, From::File).await
}

/// `POST /admin/import/caddyfile/here`: the one on this server.
pub async fn here(who: TwoStepAdminSession, posted: Posted) -> Response {
    match posted.context.state.caddy.text_to_bring().await {
        Ok(text) => read(&who, &posted.context, text, From::Here).await,
        Err(problem) => {
            crate::web::log_problem(&problem);
            refused(words::CADDY_NONE_HERE)
        }
    }
}

/// A site as the icon search and the dashboards know an app. The name it is
/// reached by inside (`jellyfin:8096`) often says which app it is when its
/// address (`watch.example.com`) doesn't.
/// The usual port of apps often put behind Caddy, for a site that goes to
/// `localhost` or an IP, where the name inside says nothing (design review,
/// 2026-12-17: no icons at all on such a list). Ports many apps share (80,
/// 3000, 8080…) aren't here.
const USUAL_PORTS: [(&str, &str); 24] = [
    ("8096", "jellyfin"),
    ("32400", "plex"),
    ("8989", "sonarr"),
    ("7878", "radarr"),
    ("8686", "lidarr"),
    ("8787", "readarr"),
    ("9696", "prowlarr"),
    ("6767", "bazarr"),
    ("5055", "seerr"),
    ("8181", "tautulli"),
    ("8123", "home-assistant"),
    ("2283", "immich"),
    ("13378", "audiobookshelf"),
    ("4533", "navidrome"),
    ("8384", "syncthing"),
    ("3001", "uptime-kuma"),
    ("9443", "portainer"),
    ("6789", "nzbget"),
    ("9091", "transmission"),
    ("5000", "frigate"),
    ("7575", "homarr"),
    ("8000", "paperless-ngx"),
    ("3002", "gitea"),
    ("8085", "qbittorrent"),
];

/// The file name the icon search starts from: the name a site is reached by
/// inside (`jellyfin:8096`), else, for `localhost` or an IP, its usual port.
fn icon_name(to: Option<&str>) -> String {
    let Some(to) = to else {
        return String::new();
    };
    let to = to.rsplit("//").next().unwrap_or(to);
    let to = to.split('/').next().unwrap_or(to);
    let (host, port) = to
        .rsplit_once(':')
        .map_or((to, None), |(host, port)| (host, Some(port)));
    let host = host.trim_matches(['[', ']']);
    let numbers = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok();
    let name = if numbers {
        port.and_then(|port| {
            USUAL_PORTS
                .iter()
                .find(|(usual, _)| *usual == port)
                .map(|(_, app)| *app)
        })
    } else {
        Some(host)
    };
    name.map(|name| [name, ".svg"].concat()).unwrap_or_default()
}

fn as_found(site: &Site, access: TileAccess) -> Found {
    let inside = icon_name(site.to.as_deref());
    Found {
        group: String::new(),
        name: site.name(),
        href: ["https://", &site.address].concat(),
        icon: inside,
        skipped: None,
        access,
        description: String::new(),
    }
}

/// What "Import from" shows for a running Traefik.
pub(super) fn traefik_piece(ui: &Ui) -> Markup {
    super::admin_imports::piece(
        ui,
        "traefik",
        "import-traefik",
        words::TRAEFIK,
        html! { (words::TRAEFIK_HOW) },
        traefik_body(None, "", ""),
    )
}

/// The same by itself, saying why Traefik couldn't be asked.
fn traefik_part(ui: &Ui, problem: &str, address: &str, name: &str) -> Markup {
    crate::web::ui::section_explained(
        ui,
        "import-traefik",
        words::TRAEFIK,
        html! { (words::TRAEFIK_HOW) },
        None,
        traefik_body(Some(problem), address, name),
    )
}

fn traefik_body(problem: Option<&str>, address: &str, name: &str) -> Markup {
    let said = problem.map(|_| "import-traefik-problem");
    html! {
            p { (words::TRAEFIK_LEAD) }
            @if let Some(problem) = problem {
                p.notice.notice-important #import-traefik-problem role="alert" { (problem) }
            }
            form method="post" action=(ADMIN_IMPORT_TRAEFIK) novalidate {
                div.field {
                    label.label for="traefik-address" { (words::TRAEFIK_ADDRESS) }
                    p.hint #traefik-address-hint { (words::TRAEFIK_ADDRESS_HINT) }
                    input.text-input #traefik-address type="url" name="address" value=(address) maxlength="300"
                        autocomplete="off" spellcheck="false" aria-describedby=(said.unwrap_or("traefik-address-hint"));
                }
                details open[!name.is_empty()] {
                    summary { (words::TRAEFIK_LOGIN) }
                    div.field {
                        label.label for="traefik-name" { (words::TRAEFIK_NAME) }
                        input.text-input #traefik-name type="text" name="name" value=(name) maxlength="200"
                            autocomplete="off" autocapitalize="off" spellcheck="false";
                    }
                    div.field {
                        label.label for="traefik-password" { (words::TRAEFIK_PASS) }
                        p.hint #traefik-password-hint { (words::TRAEFIK_PASS_HINT) }
                        input.text-input #traefik-password type="password" name="password" maxlength="500"
                            autocomplete="off" aria-describedby="traefik-password-hint";
                    }
                }
                button.button type="submit" { (words::TRAEFIK_READ) }
            }
    }
}

/// `POST /admin/import/traefik`: asks a Traefik what it serves.
pub async fn traefik(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (address, name) = (answer(&answers, "address").trim(), answer(&answers, "name"));
    let own = context.state.caddy.paths().upstream.clone();
    match crate::imports::traefik::ask(address, name, answer(&answers, "password"), &own).await {
        Ok(file) => offer(&who, &context, file, From::Traefik).await,
        Err(problem) => {
            let ui = Ui::current();
            let main = html! {
                (back())
                h1 { (words::TRAEFIK) }
                (traefik_part(&ui, &problem, address, name))
            };
            page_titled(&ui, words::TRAEFIK, true, main)
        }
    }
}

pub(super) async fn read(
    who: &TwoStepAdminSession,
    context: &Context,
    text: String,
    from: From,
) -> Response {
    let own = context.state.caddy.paths().upstream.clone();
    // Parsing is CPU work: off the request threads.
    let file = match tokio::task::spawn_blocking(move || bring::read(&text, &own)).await {
        Err(_) => return server_error(crate::auth::AuthError::Interrupted),
        Ok(Ok(file)) => file,
        Ok(Err(refusal)) => {
            return refused(match refusal {
                Refused::TooBig => words::CADDY_TOO_BIG,
                Refused::Broken => words::CADDY_BROKEN,
                Refused::NotACaddyfile => words::CADDY_NOT_ONE,
            });
        }
    };
    offer(who, context, file, from).await
}

/// Shows what was read, with a tick for each site.
async fn offer(who: &TwoStepAdminSession, context: &Context, file: File, from: From) -> Response {
    let apps = context.state.apps().in_site(Ui::chosen_site());
    let had = match apps.said_access().await {
        Err(error) => return server_error(error),
        Ok(had) => had,
    };
    let found: Vec<Found> = file
        .sites
        .iter()
        .map(|site| as_found(site, TileAccess::Same))
        .collect();
    let (icons, icons_off) = match_icons(&who.as_admin(), context, &found).await;
    let addresses = file.sites.iter().map(|site| site.address.clone()).collect();
    let looks = match apps.look_at(addresses).await {
        Err(error) => return server_error(error),
        Ok(looks) => looks,
    };
    let listing = Arc::new(Listing {
        file,
        from,
        icons,
        icons_off,
        had,
        looks,
    });
    let Some(ticket) = WAITING.keep(who.account_id().get(), Arc::clone(&listing), now()) else {
        return server_error(crate::auth::AuthError::Interrupted);
    };
    let all = listing.first_ticked();
    let chosen = Chosen {
        into: INTO_MENU,
        ticked: &all,
        who: &HashMap::new(),
    };
    list_page(who, context, &ticket, &listing, &chosen, None).await
}

/// What the list's form says.
struct Chosen<'a> {
    into: &'a str,
    ticked: &'a BTreeSet<usize>,
    who: &'a HashMap<usize, String>,
}

impl Listing {
    /// The sites that start ticked, and that "Tick all" ticks: not a main
    /// address, and not one that looks like it.
    fn first_ticked(&self) -> BTreeSet<usize> {
        (0..self.file.sites.len())
            .filter(|index| self.looks.get(*index) == Some(&Looks::Fine))
            .collect()
    }

    /// Who may open a site to start with: as now, or as its sign-in had it.
    fn first_who(&self, site: &Site) -> &'static str {
        if self.had.contains_key(&site.address) {
            KEEP
        } else {
            who_word(&site.sign_in.first_access())
        }
    }
}

/// The boxes ticked and who was chosen, only for sites the list has.
fn sent(
    listing: &Listing,
    answers: &crate::web::form::FormAnswers,
) -> (BTreeSet<usize>, HashMap<usize, String>) {
    let count = listing.file.sites.len();
    let ticked = answers
        .all("add")
        .filter_map(|index| index.parse().ok())
        .filter(|index| *index < count)
        // A site's own main address can't be ticked, whatever was sent.
        .filter(|index| !matches!(listing.looks.get(*index), Some(Looks::Main(_))))
        .collect();
    let who = (0..count)
        .filter_map(|index| {
            let word = answers.get(&["who-", &index.to_string()].concat())?;
            Some((index, word.to_string()))
        })
        .collect();
    (ticked, who)
}

async fn list_page(
    who: &TwoStepAdminSession,
    context: &Context,
    ticket: &str,
    listing: &Listing,
    chosen: &Chosen<'_>,
    problem: Option<&str>,
) -> Response {
    let dashboards = match context.dashboards().all(&who.as_admin()).await {
        Ok(dashboards) => dashboards,
        Err(error) => return server_error(error),
    };
    let (title, intro, nothing) = match listing.from {
        From::Traefik if listing.file.left.is_empty() => (
            words::TRAEFIK_TITLE,
            words::TRAEFIK_INTRO,
            words::TRAEFIK_NONE,
        ),
        From::Traefik => (
            words::TRAEFIK_TITLE,
            words::TRAEFIK_INTRO,
            words::TRAEFIK_NOTHING_USABLE,
        ),
        _ => (
            words::CADDY_TITLE,
            words::CADDY_INTRO,
            words::CADDY_NOTHING_USABLE,
        ),
    };
    let main = html! {
        (back())
        h1 #caddy-sites { (title) }
        p.lead { (intro) }
        @if let Some(problem) = problem {
            p.notice.notice-important role="alert" { (problem) }
        }
        @if listing.file.sites.is_empty() {
            p.notice.notice-important { (nothing) }
            (left_part(listing))
        } @else {
            (list_form(ticket, listing, chosen, &dashboards))
        }
    };
    page_titled(&Ui::current(), title, problem.is_some(), main)
}

fn list_form(
    ticket: &str,
    listing: &Listing,
    chosen: &Chosen<'_>,
    dashboards: &[Dashboard],
) -> Markup {
    html! {
        form method="post" action=(ADMIN_IMPORT_CADDY_CONFIRM) {
            (hidden_field("ticket", ticket))
            div.field {
                label.label for="into" { (words::CADDY_INTO) }
                select.text-input #into name="into" {
                    option value=(INTO_MENU) selected[chosen.into == INTO_MENU] { (words::CADDY_MENU) }
                    option value="new" selected[chosen.into == "new"] { (words::CADDY_NEW_DASHBOARD) }
                    @for dashboard in dashboards {
                        @let id = dashboard.id.get().to_string();
                        option value=(id) selected[id == chosen.into] { (dashboard.name) }
                    }
                }
            }
            // The first submit button of the form: what Enter presses.
            p.row-tools {
                button.button type="submit" { (words::CADDY_ADD) }
                // With scripts, "Select all" above the list does this.
                noscript {
                    button.button.button-secondary type="submit" formaction=(ADMIN_IMPORT_CADDY_TICK) name="tick" value="all" { (words::CADDY_TICK_ALL) }
                    (words::SPACE)
                    button.button.button-secondary type="submit" formaction=(ADMIN_IMPORT_CADDY_TICK) name="tick" value="none" { (words::CADDY_UNTICK_ALL) }
                }
            }
            (table_box("caddy-sites", html! {
                table.import-preview {
                    thead { tr { @for column in words::CADDY_COLUMNS { th scope="col" { (column) } } } }
                    tbody {
                        @for (index, site) in listing.file.sites.iter().enumerate() {
                            (list_row(listing, chosen, index, site))
                        }
                    }
                }
            }))
            p.hint { (words::CADDY_WHO_HINT) }
            @if listing.icons_off { p.hint { (words::CADDY_ICONS_OFF) } }
            @else if listing.icons.iter().any(Option::is_some) { p.hint { (words::CADDY_ICONS_MATCHED) } }
            @else { p.hint { (words::CADDY_ICONS_NONE) } }
            button.button type="submit" { (words::CADDY_ADD) }
            (left_part(listing))
        }
    }
}

/// The lines of the Caddyfile that aren't in the list, if any.
fn left_part(listing: &Listing) -> Markup {
    if listing.file.left.is_empty() {
        return html! {};
    }
    crate::web::ui::not_read(
        "caddy-left",
        words::CADDY_LEFT,
        Some(if listing.from == From::Traefik {
            words::TRAEFIK_LEFT_INTRO
        } else {
            words::CADDY_LEFT_INTRO
        }),
        html! {
            @for left in &listing.file.left {
                li { (words::caddy_line(left.line)) code { (left.what) } (words::COMMA) (words::caddy_why(left.why)) }
            }
        },
    )
}

fn list_row(listing: &Listing, chosen: &Chosen<'_>, index: usize, site: &Site) -> Markup {
    let name = site.name();
    let tick = ["add-", &index.to_string()].concat();
    let who = ["who-", &index.to_string()].concat();
    let first = listing.first_who(site);
    let picked = chosen.who.get(&index).map_or(first, String::as_str);
    html! {
        tr {
            td {
                @let main = matches!(listing.looks.get(index), Some(Looks::Main(_)));
                // Most likely a main address: ticked only by itself.
                @let alone = matches!(listing.looks.get(index), Some(Looks::LooksMain));
                input type="checkbox" id=(tick) name="add" value=(index) checked[chosen.ticked.contains(&index)] disabled[main] data-alone[alone];
                label.visually-hidden for=(tick) { (words::caddy_add_one(&name)) }
            }
            th scope="row" {
                @if let Some(matched) = &listing.icons[index] {
                    (crate::web::shell::item_icon(&matched.icon())) (words::SPACE)
                }
                (name)
            }
            td {
                code { (site.address) }
                @match listing.looks.get(index) {
                    Some(Looks::Main(of)) => { p.hint { (words::caddy_skipped_main(of)) } }
                    Some(Looks::LooksMain) => { p.hint { (words::CADDY_LOOKS_MAIN) } }
                    _ => {}
                }
            }
            td {
                @if let Some(to) = &site.to { code { (to) } } @else if listing.from == From::Traefik { (words::TRAEFIK_ITSELF) }
                @else { (words::CADDY_FILES) }
            }
            td {
                @if listing.from == From::Traefik { (words::traefik_sign_in(site.sign_in)) }
                @else { (words::caddy_sign_in(site.sign_in)) }
            }
            td {
                label.visually-hidden for=(who) { (words::caddy_who_one(&name)) }
                select.text-input id=(who) name=(who) {
                    @if first == KEEP {
                        option value=(KEEP) selected[picked == KEEP] { (words::CADDY_WHO_KEEP) }
                    }
                    @for (value, label) in WHO {
                        option value=(value) selected[picked == value] { (label) }
                    }
                }
            }
        }
    }
}

fn expired() -> Response {
    redirect(&[ADMIN_IMPORT, "?notice=expired"].concat())
}

/// `POST /admin/import/caddyfile/tick`: the list with every app ticked, or
/// none. Saves nothing.
pub async fn tick(who: TwoStepAdminSession, posted: PostedList) -> Response {
    let PostedList { context, answers } = posted;
    let ticket = answer(&answers, "ticket");
    let Some(listing) = WAITING.peek(ticket, who.account_id().get(), now()) else {
        return expired();
    };
    let (_, whose) = sent(&listing, &answers);
    let ticked = if answer(&answers, "tick") == "all" {
        listing.first_ticked()
    } else {
        BTreeSet::new()
    };
    let chosen = Chosen {
        into: answer(&answers, "into"),
        ticked: &ticked,
        who: &whose,
    };
    list_page(&who, &context, ticket, &listing, &chosen, None).await
}

/// `POST /admin/import/caddyfile/confirm`: adds the ticked sites.
pub async fn confirm(who: TwoStepAdminSession, posted: PostedList) -> Response {
    let PostedList { context, answers } = posted;
    let (ticket, at) = (answer(&answers, "ticket"), now());
    let account = who.account_id().get();
    let Some(listing) = WAITING.peek(ticket, account, at) else {
        return expired();
    };
    let (ticked, whose) = sent(&listing, &answers);
    let into = answer(&answers, "into");
    if ticked.is_empty() {
        let chosen = Chosen {
            into,
            ticked: &ticked,
            who: &whose,
        };
        let problem = Some(words::CADDY_NOTHING_TICKED);
        return list_page(&who, &context, ticket, &listing, &chosen, problem).await;
    }
    // Used up here, once: pressing twice adds nothing twice.
    let Some(listing) = WAITING.take(ticket, account, at) else {
        return expired();
    };
    let dashboard = match into {
        INTO_MENU => None,
        id => Some(id.parse().map_or_else(
            |_| ImportInto::New(words::CADDY_NEW_DASHBOARD_NAME.to_string()),
            |id| ImportInto::Existing(DashboardId::new(id)),
        )),
    };
    let sites: Vec<(usize, &Site)> = ticked
        .iter()
        .filter_map(|index| Some((*index, listing.file.sites.get(*index)?)))
        .collect();
    // `None`: as it is now, which only an app Bottleship had already can be.
    let access = |index: usize, site: &Site| match whose.get(&index).map(String::as_str) {
        Some(KEEP) | None if listing.had.contains_key(&site.address) => None,
        Some(word) => Some(who_access(word)),
        None => Some(site.sign_in.first_access()),
    };
    let icon = |index: usize| {
        let matched = listing.icons.get(index)?.as_ref()?;
        Some(matched.icon().word())
    };
    let brought = sites
        .iter()
        .map(|(index, site)| Brought {
            name: site.name(),
            address: site.address.clone(),
            access: access(*index, site),
            gated: site.sign_in == SignIn::Bottleship,
            icon: icon(*index),
            in_menu: dashboard.is_none(),
        })
        .collect();
    let apps = context.state.apps().in_site(Ui::chosen_site());
    let added = match apps.bring(&who, brought, context.from, at).await {
        Ok(added) => added,
        Err(error) => return server_error(error),
    };
    let (there, not): (Vec<_>, Vec<_>) = sites
        .into_iter()
        .partition(|(_, site)| added.iter().any(|(address, _)| *address == site.address));
    let new = added.iter().filter(|(_, new)| *new).count();
    let mut place = Place::Menu;
    if let Some(into) = dashboard.filter(|_| !there.is_empty()) {
        let tiles: Vec<Found> = there
            .iter()
            .map(|(index, site)| {
                let who = access(*index, site)
                    .or_else(|| listing.had.get(&site.address).cloned())
                    .unwrap_or(Access::Admins);
                let who = match who {
                    Access::Everyone => TileAccess::Same,
                    access => TileAccess::Narrower(access),
                };
                as_found(site, who)
            })
            .collect();
        let icons = there.iter().map(|(index, _)| icon(*index)).collect();
        place = onto_dashboard(&who, &context, into, &tiles, icons).await;
    }
    done_page(&who, &context, &listing, (&there, new), &not, &place).await
}

/// Where the apps went.
enum Place {
    Menu,
    Dashboard(DashboardId, String),
    /// The apps are Bottleship's, but the dashboard couldn't take them.
    Failed,
}

async fn onto_dashboard(
    who: &TwoStepAdminSession,
    context: &Context,
    into: ImportInto,
    found: &[Found],
    icons: Vec<Option<String>>,
) -> Place {
    let forms: Vec<_> = found.iter().map(tile_form).collect();
    let looked = look_up_all(forms.iter().flat_map(places_to_look_up).collect()).await;
    let tiles = forms
        .iter()
        .zip(icons)
        .filter_map(|(form, icon)| {
            Some(ImportTile {
                heading: None,
                tile: vetted(form, &looked).ok()?,
                icon,
                letter: false,
            })
        })
        .collect();
    let saved = context
        .dashboards()
        .import_tiles(&who.as_admin(), into, tiles, context.from, now())
        .await;
    match saved {
        Ok(Ok(made)) if made.added == found.len() => match made.dashboard {
            Some((id, name)) => Place::Dashboard(id, name),
            None => Place::Failed,
        },
        Ok(Ok(_)) => Place::Failed,
        Ok(Err(refused)) => {
            crate::web::log_problem(&format!("{refused:?}"));
            Place::Failed
        }
        Err(error) => {
            crate::web::log_problem(&error);
            Place::Failed
        }
    }
}

async fn done_page(
    who: &TwoStepAdminSession,
    context: &Context,
    listing: &Listing,
    (added, new): (&[(usize, &Site)], usize),
    not: &[(usize, &Site)],
    place: &Place,
) -> Response {
    let place_name = match place {
        Place::Menu => words::CADDY_THE_MENU,
        Place::Dashboard(_, name) => name,
        Place::Failed => words::CADDY_HERE_NAME,
    };
    let title = if added.is_empty() {
        words::CADDY_DONE_NONE.to_string()
    } else {
        words::caddy_done(new, added.len() - new, place_name)
    };
    let online = matches!(context.state.auth.exposure().await, Ok(Exposure::Online));
    // The editor is the owner's, and only where Bottleship is started with it.
    let may_change = listing.from == From::Here
        && context.state.caddy.paths().edit
        && is_owner(context, who.account_id()).await;
    let main = html! {
        (back())
        h1 { (title) }
        @match place {
            Place::Menu if !added.is_empty() => {
                @if !online { p.notice.notice-important { (words::CADDY_OFFLINE) } }
                p { a href=(ADMIN_SIDEBAR) { (words::CADDY_ARRANGE) } }
            }
            Place::Dashboard(id, _) => p { a href=(dashboard_url(*id)) { (words::CADDY_OPEN_DASHBOARD) } },
            Place::Failed => p.notice.notice-important { (words::CADDY_DASHBOARD_FAILED) },
            Place::Menu => {}
        }
        @if !not.is_empty() {
            p { (words::CADDY_NOT_ADDED) }
            ul { @for (_, site) in not { li { code { (site.address) } } } }
        }
        (switch_part(listing, added, may_change))
    };
    page_titled(&Ui::current(), &title, false, main)
}

/// Bottleship's sign-in for the apps that have Organizr's or none.
fn switch_part(listing: &Listing, added: &[(usize, &Site)], may_change: bool) -> Markup {
    let old: Vec<&Site> = added
        .iter()
        .map(|(_, site)| *site)
        .filter(|site| matches!(site.sign_in, SignIn::None | SignIn::Organizr(_)))
        .collect();
    let (ready, by_hand): (Vec<&Site>, Vec<&Site>) = old
        .into_iter()
        .partition(|site| may_change && site.can_switch());
    // Those open to anyone are no mistake: many apps have their own login.
    let by_hand: Vec<&Site> = by_hand
        .into_iter()
        .filter(|site| matches!(site.sign_in, SignIn::Organizr(_)))
        .collect();
    if listing.from == From::Traefik {
        return html! {
            @if !by_hand.is_empty() {
                h2 { (words::CADDY_BY_HAND) }
                p { (words::TRAEFIK_SWITCH) (words::SPACE) a href=(TRAEFIK_SIDE) { (words::TRAEFIK_SWITCH_LINK) } }
                ul { @for site in &by_hand { li { (site.name()) (words::COLON) code { (site.address) } } } }
            }
        };
    }
    html! {
        @if !ready.is_empty() {
            h2 #caddy-switch { (words::CADDY_SWITCH) }
            p { (words::CADDY_SWITCH_INTRO) }
            form method="post" action=(ADMIN_CADDYFILE_PREVIEW) {
                (hidden_field("change", "switch"))
                (table_box("caddy-switch", html! {
                    table {
                        thead { tr { @for column in words::CADDY_SWITCH_COLUMNS { th scope="col" { (column) } } } }
                        tbody {
                            @for (index, site) in ready.iter().take(MOST_SWITCHED).enumerate() {
                                @let id = ["switch-", &index.to_string()].concat();
                                tr {
                                    td {
                                        input type="checkbox" id=(id) name="address" value=(site.address)
                                            checked[matches!(site.sign_in, SignIn::Organizr(_))];
                                        label.visually-hidden for=(id) { (words::caddy_switch_one(&site.name())) }
                                    }
                                    th scope="row" { (site.name()) }
                                    td { (words::caddy_sign_in(site.sign_in)) }
                                }
                            }
                        }
                    }
                }))
                @if ready.len() > MOST_SWITCHED { p.hint { (words::CADDY_SWITCH_MANY) } }
                p.hint { (words::CADDY_SWITCH_HINT) }
                button.button type="submit" { (words::CADDY_SWITCH_BUTTON) }
            }
        }
        @if !by_hand.is_empty() {
            h2 { (words::CADDY_BY_HAND) }
            p {
                @if may_change { (words::CADDY_BY_HAND_INTRO) }
                @else if listing.from == From::Here { (words::CADDY_EDIT_OFF) }
                @else { (words::CADDY_OTHER_FILE) }
            }
            pre.config-text tabindex="0" { code { (words::CADDY_GATE_LINE) } }
            ul { @for site in &by_hand { li { (site.name()) (words::COLON) code { (site.address) } } } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::icon_name;

    #[test]
    fn icons_come_from_the_name_inside_or_the_usual_port() {
        assert_eq!(icon_name(Some("http://jellyfin:8096")), "jellyfin.svg");
        assert_eq!(icon_name(Some("localhost:8123")), "home-assistant.svg");
        assert_eq!(icon_name(Some("192.0.2.10:8989/sonarr")), "sonarr.svg");
        assert_eq!(icon_name(Some("[::1]:32400")), "plex.svg");
        // A port many apps share says nothing.
        assert_eq!(icon_name(Some("localhost:8080")), "");
        assert_eq!(icon_name(None), "");
    }
}
