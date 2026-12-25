//! Pages, Subdomains tab (2026-11-20): every subdomain in one list, and
//! one way to add one.
//!
//! A subdomain shows either an app running on the server (Bottleship's sign-in
//! in front of it, see [`super::admin_apps`]) or a website that was uploaded
//! (see [`super::admin_sites`]). To the people visiting them both are pages,
//! so both are set up here. Adding one first asks which it is, then shows that
//! kind's form; it works without JavaScript.

use axum::response::Response;
use maud::{Markup, html};

use crate::access::Access;
use crate::auth::{AdminSession, AuthError, Exposure, Session, TwoStepAdminSession};
use crate::cloudflare::{self, Mode};
use crate::web::Context;
use crate::web::form::percent_encode;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_sites::access_short;
use crate::web::pages::common::{
    ADMIN_APP, ADMIN_CADDY, ADMIN_CLOUDFLARE, ADMIN_PAGES, ADMIN_SIDEBAR, ADMIN_SITE,
    ADMIN_SITE_HIDDEN, ADMIN_SITE_MOVE, ADMIN_SUBDOMAIN_NEW, ADMIN_SUBDOMAINS, redirect,
    server_error, site_url,
};
use crate::web::text::Text;
use crate::web::ui::{
    NoticeKind, Ui, hidden_field, notice, page, screen_reader_context, secondary_button,
    submit_button, tabs,
};

/// The tabs at the top of Pages: Bottleship's own pages, subdomains, and the
/// menu. `current` is the tab being shown.
pub fn pages_tabs(ui: &Ui, current: &str) -> Markup {
    tabs(
        ui,
        Text::PagesTabsLabel,
        &[
            (ADMIN_PAGES, Text::PagesTabPages),
            (ADMIN_SUBDOMAINS, Text::PagesTabSubdomains),
            (ADMIN_SIDEBAR, Text::PagesTabMenu),
        ],
        current,
    )
}

/// What a new subdomain shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    App,
    Website,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Website => "website",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "app" => Some(Self::App),
            "website" => Some(Self::Website),
            _ => None,
        }
    }
}

/// The address a subdomain gets from what was typed: a name on its own
/// (`sonarr`) becomes `sonarr.<domain>` once Bottleship has a domain; a whole
/// address is kept as typed. The checks on the address come afterwards.
pub fn full_address(typed: &str, domain: Option<&str>) -> String {
    let typed = typed.trim();
    match domain {
        Some(domain) if !typed.is_empty() && !typed.contains('.') && !domain.is_empty() => {
            format!("{typed}.{domain}")
        }
        _ => typed.to_string(),
    }
}

/// Bottleship's own domain, when one is set (Server → Proxy).
pub async fn domain(context: &Context) -> Result<Option<String>, AuthError> {
    Ok(context.state.caddy.gate_settings().await?.domain)
}

/// The hint under the address field, naming the domain when there is one.
pub fn address_hint(ui: &Ui, domain: Option<&str>) -> String {
    match domain {
        Some(domain) => ui.t_with(Text::SubdomainAddressHint, domain),
        None => ui.t(Text::SubdomainAddressHintNoDomain).into_owned(),
    }
}

/// Whether Cloudflare is connected (a tunnel or direct), so the add form can
/// offer to make the DNS record.
pub async fn cloudflare_on(context: &Context) -> Result<bool, AuthError> {
    let stored = context
        .state
        .db
        .read(cloudflare::load)
        .await
        .map_err(AuthError::Db)?;
    Ok(stored.mode != Mode::Off)
}

/// The "make its DNS record at Cloudflare" box on the add forms. Only the
/// Admin signed in with two-factor may publish a name (as on the Cloudflare
/// page: it is the Admin's account, #177), so anyone else is told how
/// instead.
pub fn cloudflare_box(ui: &Ui, context: &Context, on: bool, owner: bool) -> Markup {
    let two_step = matches!(context.session, Some(Session::TwoStepAdmin(_)));
    html! {
        @if on && two_step && owner {
            div.choice {
                input type="checkbox" id="cloudflare" name="cloudflare" value="1" checked;
                label for="cloudflare" { (ui.t(Text::SubdomainCloudflareLabel)) }
            }
        } @else if on && !owner {
            p.hint { (ui.t(Text::SubdomainCloudflareAdminOnly)) }
        } @else if on {
            p.hint { (ui.t(Text::SubdomainCloudflareNeedsTwoStep)) }
        }
    }
}

/// Approves `address` for publishing at Cloudflare when the admin ticked the
/// box. Decided by Claude, 2026-11-20: ticking the box on the form is the
/// admin agreeing to publish that one name, so no second password prompt
/// (the Cloudflare page still asks before publishing names in bulk), because
/// The owner wants the add form to make the record. Two-step admins only.
pub async fn publish_if_asked(
    context: &Context,
    who: &TwoStepAdminSession,
    ticked: bool,
    address: &str,
) -> Result<(), AuthError> {
    // Only the Admin publishes with the Admin's Cloudflare account (#177);
    // a Co-Admin's name waits on the Cloudflare page for the Admin.
    if !ticked
        || !cloudflare_on(context).await?
        || !super::common::is_owner(context, who.account_id()).await
    {
        return Ok(());
    }
    super::admin_cloudflare::publish_one(context, who, address).await
}

/// Whether `address` is the domain itself or a name under it.
fn is_under(address: &str, domain: &str) -> bool {
    !domain.is_empty()
        && (address == domain
            || address
                .strip_suffix(domain)
                .is_some_and(|before| before.ends_with('.')))
}

/// Entries of other sites whose addresses are under this site's domain (and
/// not under the other site's own), with the site each is on: what "Move
/// these here" offers. Nothing for the site with no domain yet.
async fn entries_that_belong_here(
    context: &Context,
) -> Result<Vec<(crate::hub_site::HubSite, Vec<crate::apps::App>)>, AuthError> {
    let here = Ui::chosen_site();
    let sites = context.state.hub_sites().list().await?;
    let Some(this) = sites.iter().find(|site| site.id == here) else {
        return Ok(Vec::new());
    };
    let mut offers = Vec::new();
    for other in sites.iter().filter(|site| site.id != here) {
        let moving: Vec<_> = context
            .state
            .apps()
            .in_site(other.id)
            .list()
            .await?
            .into_iter()
            .filter(|app| {
                is_under(&app.address, &this.domain) && !is_under(&app.address, &other.domain)
            })
            .collect();
        if !moving.is_empty() {
            offers.push((other.clone(), moving));
        }
    }
    Ok(offers)
}

/// The one-time box on a site's page: entries on another site whose
/// addresses are under this site's domain, and a button that goes to the
/// ordinary move question (asked on the other site, which holds them).
fn move_here(
    ui: &Ui,
    from: &crate::hub_site::HubSite,
    moving: &[crate::apps::App],
    here: crate::hub_site::HubSiteId,
) -> Markup {
    let count = moving.len();
    let action = crate::web::site_scope::with_site(super::common::ADMIN_APPS_ORGANISE, from.id);
    html! {
        section.notice.notice-important aria-labelledby="move-here" {
            h2 #move-here { (ui.t(Text::MoveHereTitle { count })) }
            p { (ui.t_with(Text::MoveHereLead, &from.name)) }
            ul.names-list {
                @for app in moving {
                    li { strong { (app.name) } (' ') code { (app.address) } }
                }
            }
            form method="post" action=(action) {
                @for app in moving {
                    (hidden_field("id", &app.id.get().to_string()))
                }
                (hidden_field("do", "move"))
                (hidden_field("to", &here.get().to_string()))
                button.button type="submit" { (ui.t(Text::MoveHereButton)) }
            }
        }
    }
}

/// The list's own address with what was searched and how it is sorted kept,
/// and, for "Tick all shown", `all=1`.
fn list_address(search: &str, by_address: bool, all: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !search.is_empty() {
        parts.push(["q=", &percent_encode(search)].concat());
    }
    if by_address {
        parts.push("sort=address".to_string());
    }
    if all {
        parts.push("all=1".to_string());
    }
    if parts.is_empty() {
        ADMIN_SUBDOMAINS.to_string()
    } else {
        [ADMIN_SUBDOMAINS, "?", &parts.join("&")].concat()
    }
}

/// The most characters of a search that count.
const SEARCH_MOST: usize = 80;

/// `GET /admin/pages/subdomains`: every subdomain, and the first step of
/// adding one.
pub async fn list(who: AdminSession, context: Context) -> Response {
    let count: usize = context
        .query
        .get("count")
        .and_then(|text| text.parse::<usize>().ok())
        .unwrap_or(0)
        .min(1000);
    let message = match context.query.get("notice") {
        Some("site_deleted") => Some((NoticeKind::Done, Text::SiteDeletedNotice)),
        Some("site_gone") => Some((NoticeKind::Important, Text::SiteGoneNotice)),
        Some("app_saved") => Some((NoticeKind::Done, Text::AppSavedNotice)),
        Some("app_deleted") => Some((NoticeKind::Done, Text::AppDeletedNotice)),
        Some("app_gone") => Some((NoticeKind::Important, Text::SiteGoneNotice)),
        Some("apps_deleted") => Some((NoticeKind::Done, Text::AppsDeletedNotice { count })),
        Some("apps_moved") => Some((NoticeKind::Done, Text::AppsMovedNotice { count })),
        Some("none_chosen") => Some((NoticeKind::Important, Text::OrganiseNoneChosen)),
        Some("not_here") => Some((NoticeKind::Important, Text::OrganiseNotHere)),
        Some("no_site") => Some((NoticeKind::Important, Text::OrganiseNoSuchSite)),
        _ => None,
    };
    let state = &context.state;
    let (sites, apps) = match (
        state
            .sites()
            .in_hub_site(crate::web::ui::Ui::chosen_site())
            .list(&who)
            .await,
        state
            .apps()
            .in_site(crate::web::ui::Ui::chosen_site())
            .list()
            .await,
    ) {
        (Ok(sites), Ok(apps)) => (sites, apps),
        (Err(error), _) | (_, Err(error)) => return server_error(error),
    };
    let mut links = Vec::with_capacity(sites.len());
    for site in &sites {
        links.push(site_url(&context, &site.address).await);
    }
    let reading = state.caddy.look().await.caddyfile.ok();
    // Which apps the Menu tab hides (an app with no row yet is shown).
    let menu_rows = match context.sidebar().rows().await {
        Err(error) => return server_error(error),
        Ok(rows) => rows,
    };
    let hidden: Vec<i64> = menu_rows
        .iter()
        .filter(|row| row.kind == crate::sidebar::Kind::App && !row.shown)
        .filter_map(|row| row.target)
        .collect();
    // Other sites an entry can be moved to.
    let others: Vec<crate::hub_site::HubSite> = match state.hub_sites().list().await {
        Err(error) => return server_error(error),
        Ok(all) => all
            .into_iter()
            .filter(|site| site.id != crate::web::ui::Ui::chosen_site())
            .collect(),
    };
    let two_step = matches!(context.session, Some(Session::TwoStepAdmin(_)));
    let offers = if two_step {
        match entries_that_belong_here(&context).await {
            Err(error) => return server_error(error),
            Ok(offers) => offers,
        }
    } else {
        Vec::new()
    };
    let on_other_site = Ui::chosen_site() != crate::hub_site::HubSiteId::MAIN;
    // What was searched for, how the apps are sorted, and whether every
    // shown row is drawn ticked: all in the address, so none of it needs a
    // script.
    let typed: String = context
        .query
        .get("q")
        .unwrap_or("")
        .trim()
        .chars()
        .take(SEARCH_MOST)
        .collect();
    let search = typed.to_lowercase();
    let by_address = context.query.get("sort") == Some("address");
    let tick_all = two_step && context.query.get("all") == Some("1");
    let total = apps.len() + sites.len();
    let matches = |text: &str| search.is_empty() || text.to_lowercase().contains(&search);
    let mut apps: Vec<_> = apps
        .into_iter()
        .filter(|app| matches(&app.name) || matches(&app.address))
        .collect();
    if by_address {
        apps.sort_by(|first, second| first.address.cmp(&second.address));
    }
    let shown_sites: Vec<_> = sites
        .iter()
        .zip(&links)
        .enumerate()
        .filter(|(_, (site, _))| matches(&site.address))
        .collect();
    let shown = apps.len() + shown_sites.len();
    // Each thing wrong with an app's block in Caddy is a word or two in its
    // row, and explained once under the table.
    let mut wrong: Vec<(Text, Text)> = Vec::new();
    for app in &apps {
        if let Some(problem) = super::admin_apps::caddy_problem(app, reading.as_ref())
            && !wrong.contains(&problem)
        {
            wrong.push(problem);
        }
    }
    let ui = Ui::current();
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::SubdomainsTitle), crate::web::ui::PageHead::lead(ui.t(Text::SubdomainsIntro)).more(ui.t(Text::SubdomainsIntroMore))))
        (pages_tabs(&ui, ADMIN_SUBDOMAINS))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @for (from, moving) in &offers {
            (move_here(&ui, from, moving, Ui::chosen_site()))
        }
        div.list-head {
            h2 #subdomains-heading { (ui.t(Text::SubdomainsListHeading)) }
            a.button href="#add-subdomain" { (ui.t(Text::AddSiteHeading)) }
        }
        @if sites.is_empty() && apps.is_empty() && search.is_empty() {
            p { (ui.t(Text::NoSitesYet)) }
        } @else {
            form.users-search method="get" action=(ADMIN_SUBDOMAINS) role="search" {
                @if on_other_site {
                    (hidden_field("site", &Ui::chosen_site().get().to_string()))
                }
                @if by_address {
                    (hidden_field("sort", "address"))
                }
                label.visually-hidden for="subdomain-search" { (ui.t(Text::SubdomainsSearchLabel)) }
                input.text-input #subdomain-search type="search" name="q" value=(typed) maxlength=(SEARCH_MOST);
                (secondary_button(&ui, Text::SubdomainsSearchButton, None))
                span role="status" { (ui.t(Text::SubdomainsShown { shown, total })) }
                @if !search.is_empty() {
                    a href=(list_address("", by_address, false)) { (ui.t(Text::SubdomainsShowAll)) }
                }
            }
            @if two_step && !apps.is_empty() {
                (super::admin_apps_many::bar(&ui, &others))
                p #tick-all-link { a href=(list_address(&typed, by_address, true)) { (ui.t(Text::SubdomainsTickAll)) } }
            } @else if !apps.is_empty() {
                (crate::web::ui::two_factor_gate(&ui, Text::AppsNeedTwoStep))
            }
            p { (crate::web::ui::linked(&ui, Text::SubdomainsMenuNote, ADMIN_SIDEBAR)) }
            (table_box("subdomains-heading", html! {
                table.users.ordered.subdomain-rows {
                    caption.visually-hidden { (ui.t(Text::SubdomainsTableName)) }
                    thead {
                        tr {
                            (super::row_order::heading(&ui))
                            @if two_step {
                                th scope="col" {
                                    span.visually-hidden { (ui.t(Text::TickToChoose)) }
                                    input.pick-box.needs-script #tick-all type="checkbox" hidden aria-label=(ui.t(Text::SubdomainsTickAll));
                                }
                            }
                            th scope="col" aria-sort=(if by_address { "none" } else { "ascending" }) {
                                a href=(list_address(&typed, false, false)) { (ui.t(Text::SortByName)) }
                                (' ') "/" (' ')
                                a href=(list_address(&typed, true, false)) { (ui.t(Text::SortByAddress)) }
                            }
                            th scope="col" { (ui.t(Text::ColumnShowing)) }
                            th scope="col" { (ui.t(Text::ColumnWhoCanOpen)) }
                            th scope="col" { (ui.t(Text::ColumnMenu)) }
                            th scope="col" { span.visually-hidden { (ui.t(Text::ManageSiteLink)) } }
                        }
                    }
                    tbody {
                        @for app in &apps {
                            tr {
                                // Apps have no order of their own here; the
                                // Menu tab has it.
                                td.order-cell {}
                                @if two_step {
                                    td.pick-cell { (super::admin_apps_many::tick_box(&ui, app, tick_all)) }
                                }
                                th scope="row" {
                                    (app.name) (' ')
                                    small { code { (app.address) } }
                                }
                                td.cell-wrap {
                                    (ui.t(Text::SubdomainShowsApp))
                                    br;
                                    @match super::admin_apps::caddy_problem(app, reading.as_ref()) {
                                        Some((short, _)) => strong.address-clash { (ui.t(short)) },
                                        None => small { (super::admin_apps::caddy_status(&ui, app, reading.as_ref())) },
                                    }
                                }
                                td {
                                    (ui.t(access_short(&app.access)))
                                    @if app.access == Access::Everyone {
                                        br; strong.open-marker { (ui.t(Text::OpenAppMarker)) }
                                    }
                                    @if app.home_only { br; (ui.t(Text::HomeOnlyShort)) }
                                    @if app.api_key_hash.is_some() { br; (ui.t(Text::ApiKeyShort)) }
                                }
                                td {
                                    @if hidden.contains(&app.id.get()) {
                                        (ui.t(Text::HiddenFromMenuShort))
                                    } @else {
                                        (ui.t(Text::InMenuShort))
                                    }
                                }
                                td.users-actions {
                                    a.button.button-secondary href=(format!("{}?id={}", ADMIN_APP, app.id.get())) {
                                        (ui.t(Text::ManageSiteLink))
                                        (screen_reader_context(&ui, Text::ForName, &app.name))
                                    }
                                }
                            }
                        }
                        @for (index, (site, link)) in &shown_sites {
                            tr {
                                (super::row_order::cell(&ui, &super::row_order::Place {
                                    action: ADMIN_SITE_MOVE,
                                    id: &site.id.get().to_string(),
                                    also: None,
                                    name: &site.address,
                                    first: *index == 0,
                                    last: index + 1 == sites.len(),
                                }))
                                @if two_step {
                                    td.pick-cell {}
                                }
                                th scope="row" {
                                    a href=(link) { (site.address) }
                                    @if site.bottleships_own {
                                        br; strong.address-clash { (ui.t(Text::SiteAddressIsBottleshipsBadge)) }
                                    }
                                }
                                td {
                                    (ui.t(Text::SubdomainShowsWebsite))
                                    @if let Some(live) = site.live_version() {
                                        br; small { (ui.t(Text::VersionNumber { number: live.number })) }
                                    }
                                }
                                td { (ui.t(access_short(&site.access))) }
                                td {
                                    @if site.hidden {
                                        (ui.t(Text::HiddenFromMenuShort))
                                    } @else {
                                        (ui.t(Text::InMenuShort))
                                    }
                                }
                                td.users-actions {
                                    @if site.hidden {
                                        (site_button(&ui, ADMIN_SITE_HIDDEN, site, ("hidden", "0"), Text::ShowInMenuButton))
                                    } @else {
                                        (site_button(&ui, ADMIN_SITE_HIDDEN, site, ("hidden", "1"), Text::HideFromMenuButton))
                                    }
                                    (' ')
                                    a.button.button-secondary href=(format!("{}?id={}", ADMIN_SITE, site.id.get())) {
                                        (ui.t(Text::ManageSiteLink))
                                        (screen_reader_context(&ui, Text::ManageSiteContext, &site.address))
                                    }
                                }
                            }
                        }
                    }
                }
            }))
            (super::row_order::script(&ui))
            @if two_step && !apps.is_empty() {
                script src=(crate::web::assets::SUBDOMAIN_TICKS_SCRIPT_PATH) defer {}
            }
        }
        @if !wrong.is_empty() {
            dl.row-problems {
                @for (short, full) in &wrong {
                    dt { strong.address-clash { (ui.t(*short)) } }
                    dd { (ui.t(*full)) }
                }
            }
        }
        // Only a Caddyfile has such a line.
        @if !apps.is_empty() && !ui.traefik {
            p { (ui.t(Text::AppGateLineIntro)) }
            pre.config-text tabindex="0" { code { (crate::caddy::GATE_IMPORT_LINE) } }
        }

        h2 #add-subdomain { (ui.t(Text::AddSiteHeading)) }
        form method="get" action=(ADMIN_SUBDOMAIN_NEW) {
            fieldset.field {
                legend.label { (ui.t(Text::SubdomainKindLegend)) }
                div.choices {
                    (kind_choice(&ui, Kind::App, Text::SubdomainKindApp, Text::SubdomainKindAppHint, true))
                    (kind_choice(&ui, Kind::Website, Text::SubdomainKindWebsite, Text::SubdomainKindWebsiteHint, false))
                }
            }
            (submit_button(&ui, Text::ContinueButton))
        }
    };
    page(&ui, Text::SubdomainsTitle, false, main)
}

fn kind_choice(ui: &Ui, kind: Kind, label: Text, hint: Text, checked: bool) -> Markup {
    let id = format!("kind-{}", kind.word());
    let hint_id = format!("{id}-hint");
    html! {
        div.choice {
            input type="radio" id=(id) name="kind" value=(kind.word()) checked[checked] aria-describedby=(hint_id);
            label for=(id) {
                (ui.t(label))
                br;
                small #(hint_id) { (ui.t(hint)) }
            }
        }
    }
}

/// A one-click button for a website in the menu column. Screen readers hear
/// which subdomain it is for.
fn site_button(
    ui: &Ui,
    action: &str,
    site: &crate::sites::SiteInfo,
    value: (&'static str, &'static str),
    text: Text,
) -> Markup {
    html! {
        form method="post" action=(action) {
            (hidden_field("id", &site.id.get().to_string()))
            (hidden_field(value.0, value.1))
            (secondary_button(ui, text, Some((Text::ManageSiteContext, &site.address))))
        }
    }
}

/// `GET /admin/pages/subdomains/new?kind=app|website`: the second step, the
/// form for the kind chosen.
pub async fn new(who: AdminSession, context: Context) -> Response {
    match context.query.get("kind").and_then(Kind::from_word) {
        Some(Kind::App) => super::admin_apps::new_form(who, context).await,
        Some(Kind::Website) => super::admin_sites::new_form(who, context).await,
        None => redirect(&[ADMIN_SUBDOMAINS, "#add-subdomain"].concat()),
    }
}

/// The top of either add form: the tabs, the title, and which kind was
/// chosen, with a way back to choose again.
pub fn new_heading(ui: &Ui, kind: Kind) -> Markup {
    let chosen = match kind {
        Kind::App => Text::SubdomainKindApp,
        Kind::Website => Text::SubdomainKindWebsite,
    };
    html! {
        h1 { (ui.t(Text::AddSiteHeading)) }
        (pages_tabs(ui, ""))
        p {
            (ui.t(Text::SubdomainKindChosen)) (' ') strong { (ui.t(chosen)) }
            (' ')
            a href=([ADMIN_SUBDOMAINS, "#add-subdomain"].concat()) { (ui.t(Text::SubdomainKindChange)) }
        }
    }
}

/// What is still to do by hand after adding a subdomain, as steps: the DNS
/// record (unless Cloudflare makes it) and sending the settings to Caddy.
pub async fn steps_left(context: &Context, address: &str, kind: Kind) -> Result<Markup, AuthError> {
    let ui = Ui::current();
    let online = matches!(context.state.auth.exposure().await?, Exposure::Online);
    let name = address.to_ascii_lowercase();
    let (on, published) = context
        .state
        .db
        .read(move |db| {
            let stored = cloudflare::load(db)?;
            Ok((
                stored.mode != Mode::Off,
                cloudflare::approved(db)?.contains(&name),
            ))
        })
        .await
        .map_err(AuthError::Db)?;
    // Caddy serves apps always, and websites once Bottleship is online.
    let send_to_caddy = kind == Kind::App || online;
    Ok(html! {
        section.card aria-labelledby="steps-heading" {
            h2 #steps-heading { (ui.t(Text::SubdomainStepsHeading)) }
            ol {
                li {
                    @if published {
                        (ui.t(Text::SubdomainStepDnsCloudflare)) (' ')
                        a href=(ADMIN_CLOUDFLARE) { (ui.t(Text::AdminCloudflareLink)) }
                    } @else if on {
                        (ui.t(Text::SubdomainStepDnsPublish)) (' ')
                        a href=(ADMIN_CLOUDFLARE) { (ui.t(Text::AdminCloudflareLink)) }
                    } @else {
                        (ui.t_with(Text::SubdomainStepDnsByHand, address))
                    }
                }
                @if send_to_caddy {
                    li {
                        (ui.t(Text::SubdomainStepSendCaddy)) (' ')
                        a href=(ADMIN_CADDY) { (ui.t(Text::AdminCaddyLink)) }
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_on_its_own_gets_the_domain() {
        assert_eq!(
            full_address("sonarr", Some("example.com")),
            "sonarr.example.com"
        );
        assert_eq!(
            full_address("\ttv.example.com\n", Some("example.com")),
            "tv.example.com"
        );
        assert_eq!(full_address("sonarr", None), "sonarr");
        assert_eq!(full_address("", Some("example.com")), "");
    }

    #[test]
    fn only_the_two_kinds_are_read() {
        assert_eq!(Kind::from_word("app"), Some(Kind::App));
        assert_eq!(Kind::from_word("website"), Some(Kind::Website));
        assert_eq!(Kind::from_word(&"app".to_uppercase()), None);
    }
}
