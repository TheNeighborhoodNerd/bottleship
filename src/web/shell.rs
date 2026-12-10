//! The frame around every page: top bar, sidebar and settings menu (step 24,
//! s47, modelled on how Organizr v3 is laid out; see `DESIGN.md`).
//!
//! The gate builds a [`Shell`] for each request ([`build`]): who is looking,
//! their light/dark and fold choices, and the sidebar items they may see.
//! [`crate::web::ui`] draws it around every page. Pages themselves never draw
//! a menu.
//!
//! **No JavaScript is needed.** The fold button, the light/dark button and
//! sign-out are small forms; the phone drawer is the `#sidebar` address
//! (opened by a link, shown by `:target`). `static/shell.js` only makes the
//! two buttons instant.

use std::sync::Arc;

use maud::{Markup, html};

use crate::access::{Viewer, may_see};
use crate::auth::{AuthError, Exposure, Session, ViewMode};
use crate::hub_site::{HubSite, HubSiteId};
use crate::sidebar::personal::{MenuChoice, MenuItem, PersonalMenu};
use crate::sidebar::{Candidate, Entry, Icon, Kind, Sidebar, assemble};
use crate::web::AppState;
use crate::web::assets::{BRAND_ICON_PATH, SPRITE_PATH};
use crate::web::pages::common::{
    ACCOUNT, ACCOUNT_COLOURS, ADMIN_HOME, ADMIN_HUB_SITE, ADMIN_HUB_SITE_FOLD, ADMIN_HUB_SITE_NEW,
    ADMIN_MONITOR, ADMIN_NAV, ADMIN_NETWORK_MAP, ADMIN_SECURITY, CONTAINERS, DASHBOARD, DASHBOARDS,
    HOME, MACHINES, NOTIFICATIONS, SEARCH, SEARCH_JSON, SIGN_OUT, SITE_NAV, STATUS, current, shown,
    sign_in_then,
};
use crate::web::pages::view::ACCOUNT_VIEW;
use crate::web::text::Text;
use crate::web::ui::{FAVICON_PATH, LOGO_PATH, NEW_TAB_REL, Ui};

/// Who is looking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Who {
    /// Not signed in: a top bar, no sidebar.
    #[default]
    Visitor,
    /// Signed in, not an admin: the sidebar without Settings.
    Member,
    Admin,
}

/// What the frame needs for one request.
#[derive(Debug, Clone, Default)]
pub struct Shell {
    pub who: Who,
    /// The person's name, for the account menu.
    pub username: Arc<str>,
    pub mode: ViewMode,
    pub folded: bool,
    /// This person's quick-access pages (#324), in their order: every item
    /// that leads somewhere for them, shown or not. The same in every theme.
    pub menu: Arc<[MenuEntry]>,
    pub items: Arc<[Entry]>,
    /// Inbox messages not read yet, spam not counted (admins only).
    pub unread: i64,
    /// Notifications not read yet (#323), for everyone signed in.
    pub notifications_unread: i64,
    /// The site whose settings this admin page shows (step 48a): the one in
    /// `?site=`, or the main site when that is missing or unknown.
    pub site: HubSiteId,
    /// The hub's sites, for the settings menu (admins only).
    pub sites: Arc<[MenuSite]>,
    /// Which optional features are on (#301), read once per request.
    pub features: crate::features::Features,
    /// At least one machine is added (admins; always true for members, who
    /// are never offered Ghostship's pages).
    pub machines: bool,
}

/// One item of a person's own menu, with where it leads for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuEntry {
    pub item: MenuItem,
    pub href: &'static str,
    /// In the sidebar (the person may hide it on Account → Your menu).
    pub shown: bool,
    /// Its page only fills through Ghostship and no machine is added yet:
    /// drawn greyed, saying why (2026-11-28). It still leads to its page,
    /// whose empty state links to Settings → Machines.
    pub waits_for_ghostship: bool,
}

/// What decides where a menu item leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MenuContext {
    pub who: Who,
    /// There is a dashboard to open: admins always (they make them); a
    /// member only once a board is shared with them (2026-11-26).
    pub dashboards: bool,
    /// Which optional features are on (#301), for items that need one.
    pub features: crate::features::Features,
    /// At least one machine is added, so Ghostship can fill its pages.
    pub machines: bool,
}

/// Whether an item's page is filled only by a machine's Ghostship.
pub fn needs_ghostship(item: MenuItem) -> bool {
    matches!(
        item,
        MenuItem::Machines | MenuItem::Containers | MenuItem::Security
    )
}

/// Where `item` leads for this person, or `None` if nowhere: then it isn't
/// drawn or offered. Each item's address is chosen here from the role and
/// what is on. Everything but Home and Dashboards is admin only
/// (2026-11-28): members get no host, machine or uptime pages from the
/// menu. The page's own guard
/// still decides; this only keeps the menu from offering a closed door.
pub fn menu_target(item: MenuItem, at: &MenuContext) -> Option<&'static str> {
    let admin = at.who == Who::Admin;
    match item {
        MenuItem::Home => Some(HOME),
        MenuItem::Dashboards => (admin || at.dashboards).then_some(DASHBOARDS),
        // Admin only (2026-11-28): members see uptime only where an admin
        // puts it on a page, never from the menu.
        MenuItem::Status => admin.then_some(ADMIN_MONITOR),
        MenuItem::Network => admin.then_some(ADMIN_NETWORK_MAP),
        MenuItem::Machines => admin.then_some(MACHINES),
        MenuItem::Containers => admin.then_some(CONTAINERS),
        MenuItem::Security => (admin && at.features.security).then_some(ADMIN_SECURITY),
    }
}

/// The menu as drawn and offered: the person's choices, less what leads
/// nowhere for them.
pub fn menu_entries(choices: &[MenuChoice], at: &MenuContext) -> Vec<MenuEntry> {
    choices
        .iter()
        .filter_map(|choice| {
            menu_target(choice.item, at).map(|href| MenuEntry {
                item: choice.item,
                href,
                shown: choice.shown,
                waits_for_ghostship: !at.machines && needs_ghostship(choice.item),
            })
        })
        .collect()
}

/// An item's words.
pub fn menu_label(item: MenuItem) -> Text {
    match item {
        MenuItem::Home => Text::NavHome,
        MenuItem::Dashboards => Text::NavDashboards,
        MenuItem::Status => Text::NavStatus,
        MenuItem::Network => Text::NavNetwork,
        MenuItem::Machines => Text::NavMachines,
        MenuItem::Containers => Text::NavContainers,
        MenuItem::Security => Text::NavSecurity,
    }
}

/// An item's icon in the sprite.
pub fn menu_icon(item: MenuItem) -> &'static str {
    match item {
        MenuItem::Home => "house",
        MenuItem::Dashboards => "layout-dashboard",
        MenuItem::Status => "activity",
        MenuItem::Network => "network",
        MenuItem::Machines => "server",
        MenuItem::Containers => "box",
        MenuItem::Security => "shield-check",
    }
}

/// One site in the settings menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuSite {
    pub id: HubSiteId,
    pub name: Arc<str>,
    pub domain: Arc<str>,
    pub main: bool,
    /// Bottleship answers on its domain (see [`HubSite::is_live`]).
    pub live: bool,
    /// This admin left its group open.
    pub open: bool,
}

impl Shell {
    /// The site being edited, when there is more than one site to choose
    /// from.
    pub fn current_site(&self) -> Option<&MenuSite> {
        self.sites.iter().find(|site| site.id == self.site)
    }

    pub fn several_sites(&self) -> bool {
        self.sites.len() > 1
    }
}

impl Shell {
    pub fn signed_in(&self) -> bool {
        self.who != Who::Visitor
    }
}

/// How a request reached Bottleship, for working out where its websites are.
#[derive(Debug, Clone)]
pub struct Reach {
    pub online: bool,
    pub host: Option<String>,
    pub at_home: bool,
}

/// Where a website or an app is opened (see `common::site_url`).
pub fn site_link(reach: &Reach, address: &str) -> String {
    if reach.online {
        return format!("https://{address}/");
    }
    let port = reach
        .host
        .as_deref()
        .and_then(|host| host.rsplit_once(':'))
        .map(|(_, port)| port)
        .filter(|port| !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()))
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    format!("http://{address}{port}/")
}

/// The sidebar candidates this viewer may see: pages, websites and apps.
/// Each list is already filtered through [`crate::access`].
pub async fn candidates(
    state: &AppState,
    viewer: &Viewer,
    reach: &Reach,
    site: HubSiteId,
) -> Result<Vec<Candidate>, AuthError> {
    let mut found = Vec::new();
    for page in state.pages().in_site(site).menu(viewer).await? {
        if !page.draft {
            found.push(Candidate {
                kind: Kind::Page,
                target: page.id.get(),
                name: page.title,
                href: format!("{}{}", crate::web::pages::common::PAGE_PREFIX, page.slug),
            });
        }
    }
    for site in state.sites().in_hub_site(site).menu(viewer).await? {
        found.push(Candidate {
            kind: Kind::Site,
            target: site.id,
            href: site_link(reach, &site.address),
            name: site.address,
        });
    }
    // Apps live at their own address behind Caddy, so there is only
    // somewhere to open them once Bottleship is online.
    if reach.online {
        for app in state.apps().in_site(site).list().await? {
            if may_see(&app.access.visibility(), viewer) && (!app.home_only || reach.at_home) {
                found.push(Candidate {
                    kind: Kind::App,
                    target: app.id.get(),
                    href: site_link(reach, &app.address),
                    name: app.name,
                });
            }
        }
    }
    Ok(found)
}

/// Works out the frame for one request.
pub async fn build(
    state: &AppState,
    session: Option<&Session>,
    cookie_mode: ViewMode,
    reach: &Reach,
    asked_site: Option<&str>,
) -> Result<Shell, AuthError> {
    let Some(session) = session else {
        return Ok(Shell {
            mode: cookie_mode,
            ..Shell::default()
        });
    };
    let who = match session {
        Session::Admin(_) | Session::TwoStepAdmin(_) => Who::Admin,
        Session::Member(_) => Who::Member,
    };
    let Some((username, prefs)) = state.auth.shell_account(session.account_id()).await? else {
        return Ok(Shell {
            mode: cookie_mode,
            ..Shell::default()
        });
    };
    let viewer = state.sites().viewer_for(Some(session)).await?;
    let found = candidates(state, &viewer, reach, HubSiteId::MAIN).await?;
    let rows = Sidebar::new(state.db.clone()).rows().await?;
    let dashboards = who == Who::Admin
        || !state
            .dashboards()
            .menu(&viewer, reach.at_home)
            .await?
            .is_empty();
    let features = crate::features::Features::load(&state.db)
        .await
        .map_err(AuthError::Db)?;
    let choices = PersonalMenu::new(state.db.clone())
        .load(session.account_id(), who == Who::Admin)
        .await?;
    // Only admins are offered Ghostship's pages, so only they need to know.
    let machines = who != Who::Admin
        || state
            .db
            .read(crate::overview::any_machine)
            .await
            .map_err(AuthError::Db)?;
    let menu = menu_entries(
        &choices,
        &MenuContext {
            who,
            dashboards,
            features,
            machines,
        },
    );
    let unread = if who == Who::Admin && features.contact {
        crate::contact::Messages::new(state.db.clone())
            .new_count()
            .await?
    } else {
        0
    };
    let (account, admin) = (session.account_id().get(), who == Who::Admin);
    let notifications_unread = state
        .db
        .read(move |db| crate::notifications::unread_count(db, account, admin))
        .await
        .map_err(AuthError::Db)?;
    let (site, sites) = if who == Who::Admin {
        let all = state.hub_sites().list().await?;
        let chosen = crate::hub_site::chosen(&all, asked_site);
        let folds = state.hub_sites().folds(session.account_id().get()).await?;
        let menu: Vec<MenuSite> = all
            .iter()
            .map(|site| MenuSite {
                id: site.id,
                name: site.name.as_str().into(),
                domain: site.domain.as_str().into(),
                main: site.is_main(),
                live: HubSite::is_live(site),
                open: folds.iter().any(|(id, open)| *id == site.id && *open),
            })
            .collect();
        (chosen, menu)
    } else {
        (HubSiteId::MAIN, Vec::new())
    };
    Ok(Shell {
        who,
        unread,
        notifications_unread,
        site,
        sites: sites.into(),
        features,
        machines,
        username: username.into(),
        mode: prefs.mode,
        folded: prefs.folded,
        menu: menu.into(),
        items: assemble(&found, &rows, &viewer).into(),
    })
}

/// A small picture from the icon sprite. Decorative: the words next to it
/// (or the button's `aria-label`) carry the meaning.
pub fn icon(name: &str) -> Markup {
    html! {
        svg.icon aria-hidden="true" focusable="false" {
            use href=(format!("{SPRITE_PATH}#{name}")) {}
        }
    }
}

/// An item's picture: a built-in icon, or a kept picture.
pub fn item_icon(icon_of: &Icon) -> Markup {
    match icon_of {
        Icon::Ui(name) => icon(name),
        Icon::Selfhst(slug) => html! {
            img.item-icon src=(format!("/icon/selfhst/{slug}")) alt="" width="20" height="20";
        },
        Icon::Upload(id) => html! {
            img.item-icon src=(format!("/icon/upload/{id}")) alt="" width="20" height="20";
        },
    }
}

/// An item's picture: an app with no picture of its own gets its first
/// letter on a colour, in every theme (2026-11-26: every theme needs app
/// colours, not only Default). Well-known apps have a fixed colour, others
/// one from their name ([`crate::theme::app_colours`]). High contrast keeps
/// the plain icon. Decorative: its name is beside it.
pub fn named_icon(ui: &Ui, kind: Kind, label: &str, icon_of: &Icon) -> Markup {
    let plain = matches!(icon_of, Icon::Ui(name) if name == kind.default_icon());
    // High contrast is each person's own switch, not a site theme.
    let high_contrast = ui.personal.high_contrast;
    match label.chars().find(|c| c.is_alphanumeric()) {
        Some(first) if kind == Kind::App && plain && !high_contrast => {
            let hue = crate::theme::app_colours::hue_for(label);
            html! {
                span class=(format!("letter-icon tint-{}", hue.key)) aria-hidden="true" {
                    (first.to_uppercase())
                }
            }
        }
        _ => item_icon(icon_of),
    }
}

fn next_mode(mode: ViewMode) -> ViewMode {
    match mode {
        ViewMode::Auto => ViewMode::Light,
        ViewMode::Light => ViewMode::Dark,
        ViewMode::Dark => ViewMode::Auto,
    }
}

/// What the colour button says while the person is in `mode`.
fn mode_label(ui: &Ui, mode: ViewMode) -> String {
    ui.t(Text::ShellModeSwitch {
        now: mode,
        next: next_mode(mode),
    })
    .into_owned()
}

fn mode_icon(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::Auto => "sun-moon",
        ViewMode::Light => "sun",
        ViewMode::Dark => "moon",
    }
}

/// The top bar: menu buttons, the brand, then the colour switch and the
/// account menu at the end.
pub fn top_bar(ui: &Ui) -> Markup {
    let shell = &ui.shell;
    let next = next_mode(shell.mode);
    let fold_to = if shell.folded { "0" } else { "1" };
    html! {
        header.site-header {
            @if shell.signed_in() {
                a.icon-button.menu-open href="#sidebar" aria-label=(ui.t(Text::ShellOpenMenu)) {
                    (icon("menu"))
                }
                form.fold-form method="post" action=(ACCOUNT_VIEW) novalidate {
                    input type="hidden" name="fold" value=(fold_to);
                    input type="hidden" name="back" value=(&*ui.here);
                    button.icon-button type="submit"
                        aria-label=(ui.t(if shell.folded { Text::ShellUnfoldMenu } else { Text::ShellFoldMenu }))
                        data-other-label=(ui.t(if shell.folded { Text::ShellFoldMenu } else { Text::ShellUnfoldMenu })) {
                        (icon("panel-left"))
                    }
                }
            }
            a.brand href=(HOME) {
                @if let Some(version) = ui.logo_version {
                    // A wide logo replaces the icon and the name.
                    img.site-logo src=(format!("{}?v={}", LOGO_PATH, version)) alt=(ui.site_name);
                } @else {
                    (brand_picture(ui))
                    // Bottleship's own name is its logo, in the brand's letters
                    // (BRAND.md); an owner's own name keeps the theme's.
                    span.site-name.wordmark[&*ui.site_name == crate::auth::DEFAULT_SITE_NAME] { (ui.site_name) }
                    @if !ui.tagline.is_empty() {
                        span.tagline { (ui.tagline) }
                    }
                }
            }
            @if ui.home_network_only {
                p.local-badge { (ui.t(Text::HomeNetworkBadge)) }
            }
            div.bar-end {
                @if shell.signed_in() {
                    a.icon-button.search-open href=(SEARCH)
                        aria-label=(ui.t(if is_default(ui) { Text::SearchOpenField } else { Text::SearchOpen }))
                        data-search=(SEARCH_JSON)
                        data-label=(ui.t(Text::SearchLabel))
                        data-hint=(ui.t(Text::SearchHint))
                        data-nothing=(ui.t(Text::SearchNothing))
                        data-found=(ui.t(Text::SearchFound))
                        data-close=(ui.t(Text::BoardEditClose)) {
                        (icon("search"))
                        // The Default theme draws search as a field.
                        @if is_default(ui) {
                            span.search-words aria-hidden="true" { (ui.t(Text::SearchField)) }
                        }
                    }
                }
                // A theme with one set of colours has nothing to switch
                // (unless an admin's own CSS adds more).
                @if ui.theme_has_dark || ui.custom_css_version.is_some() {
                    form.mode-form method="post" action=(ACCOUNT_VIEW)
                        data-label-auto=(mode_label(ui, ViewMode::Auto))
                        data-label-light=(mode_label(ui, ViewMode::Light))
                        data-label-dark=(mode_label(ui, ViewMode::Dark)) novalidate {
                        input type="hidden" name="mode" value=(next.word());
                        input type="hidden" name="back" value=(&*ui.here);
                        button.icon-button type="submit"
                            aria-label=(mode_label(ui, shell.mode)) {
                            (icon(mode_icon(shell.mode)))
                        }
                    }
                }
                @if shell.signed_in() {
                    details.account-menu {
                        summary aria-label=(ui.t_with(Text::ShellAccountMenu, &shell.username)) {
                            (icon("user"))
                            span.account-name { (shell.username) }
                            (icon("chevron-down"))
                        }
                        ul {
                            li { a href=(ACCOUNT) aria-current=[current(ui, ACCOUNT)] { (ui.t(Text::NavAccount)) } }
                            // Report to Admin / Report to Dev (#468), with the page it came from.
                            li { a href=(crate::web::pages::common::report_from(&ui.here)) aria-current=[current(ui, crate::web::pages::common::REPORT)] { (ui.t(Text::NavReport)) } }
                            li { a href=(crate::web::pages::common::WHATS_NEW) aria-current=[current(ui, crate::web::pages::common::WHATS_NEW)] { (ui.t(Text::NavWhatsNew)) } }
                            (colour_menu(ui))
                            li {
                                form method="post" action=(SIGN_OUT) novalidate {
                                    button.menu-button type="submit" {
                                        (icon("log-out"))
                                        (ui.t(Text::NavSignOut))
                                    }
                                }
                            }
                        }
                    }
                } @else {
                    a.button.button-secondary href=(sign_in_then(&ui.here)) { (ui.t(Text::NavSignIn)) }
                }
            }
        }
    }
}

/// A colour set's swatch: a small circle in its button colour. A fill
/// attribute, not a style, because the page's content rule allows no inline
/// styles. Decorative: the words or `aria-label` beside it name the set.
pub fn swatch(colour: &str) -> Markup {
    html! {
        svg viewBox="0 0 20 20" aria-hidden="true" focusable="false" {
            circle cx="10" cy="10" r="9" fill=(colour) {}
        }
    }
}

/// A colour set's swatch: its page colour with its accent in the middle, so
/// a night set looks dark and a day set light at a glance (2026-11-28:
/// the accent alone made "Quiet, day" look like the dark one).
pub fn set_swatch(set: &crate::theme::scene::ColourSet) -> Markup {
    html! {
        svg viewBox="0 0 20 20" aria-hidden="true" focusable="false" {
            circle cx="10" cy="10" r="9" fill=(set.colours.background) {}
            circle.swatch-dot cx="10" cy="10" r="4.5" fill=(set.colours.button) {}
        }
    }
}

/// A small picture of a page in `palette`'s own colours (#442): the same
/// whichever theme is in use, so each theme shows what it would look like.
/// Drawn with SVG fills, which the page's content rules allow; every colour
/// is a checked `#rrggbb`.
pub fn theme_preview(palette: &crate::theme::manifest::Palette) -> Markup {
    html! {
        svg.theme-preview viewBox="0 0 120 72" aria-hidden="true" focusable="false" {
            rect x="0.5" y="0.5" width="119" height="71" rx="4" fill=(palette.background) stroke=(palette.border) {}
            rect x="1" y="1" width="26" height="70" fill=(palette.surface) {}
            rect x="6" y="10" width="16" height="4" rx="1" fill=(palette.link) {}
            rect x="6" y="19" width="16" height="3" rx="1" fill=(palette.muted) {}
            rect x="6" y="27" width="16" height="3" rx="1" fill=(palette.muted) {}
            rect x="35" y="10" width="78" height="46" rx="4" fill=(palette.surface) stroke=(palette.border) {}
            rect x="41" y="17" width="40" height="5" rx="1" fill=(palette.text) {}
            rect x="41" y="27" width="62" height="3" rx="1" fill=(palette.muted) {}
            rect x="41" y="33" width="50" height="3" rx="1" fill=(palette.muted) {}
            rect x="41" y="42" width="28" height="9" rx="3" fill=(palette.button) {}
            rect x="46" y="45.5" width="18" height="2" rx="1" fill=(palette.button_text) {}
            rect x="76" y="45.5" width="26" height="2" rx="1" fill=(palette.link) {}
        }
    }
}

/// The fun theme's colour sets in the account menu (step 26), as the
/// mockups have them: a swatch for each, plus the site's choice. Plain form
/// buttons, so no JavaScript is needed. Nothing when the theme has no sets
/// or this browser switched the theme off.
fn colour_menu(ui: &Ui) -> Markup {
    let Some(shown) = ui.scene_set() else {
        return html! {};
    };
    let sets = crate::theme::scene::sets(&ui.theme);
    if sets.is_empty() {
        return html! {};
    }
    html! {
        li.colour-menu {
            form method="post" action=(ACCOUNT_COLOURS) novalidate {
                input type="hidden" name="back" value=(&*ui.here);
                fieldset {
                    legend { (ui.t(Text::AccountColourSetLegend)) }
                    div.swatches {
                        @for set in sets {
                            button.swatch type="submit" name="colour_set" value=(set.key)
                                aria-label=(set.name) title=(set.name)
                                aria-pressed=(if set.key == shown { "true" } else { "false" }) {
                                (set_swatch(set))
                            }
                        }
                    }
                    button.menu-button type="submit" name="colour_set" value="site" {
                        (ui.t(Text::AccountColourSetSite))
                    }
                }
            }
        }
    }
}

/// The picture beside the name: the admin's icon, or Bottleship's own mark
/// (wider than it is tall).
fn brand_picture(ui: &Ui) -> Markup {
    html! {
        @match ui.icon_version {
            Some(version) => {
                img.brand-icon src=(format!("{FAVICON_PATH}?v={version}")) alt="" width="28" height="28";
            }
            None => {
                img.brand-icon.brand-mark src=(BRAND_ICON_PATH) alt="" width="44" height="22";
            }
        }
    }
}

fn is_here(ui: &Ui, href: &str) -> bool {
    let here = ui.here.split('?').next().unwrap_or("");
    here == href
}

/// One sidebar link. Folded, the words stay in the page (visually hidden) and
/// show as a tooltip. `cut` cuts the words into ransom-note letters
/// ([`side_words`]).
fn side_link(
    href: &str,
    label: &str,
    picture: Markup,
    here: bool,
    external: bool,
    cut: bool,
) -> Markup {
    html! {
        li {
            a href=(href) title=(label) aria-current=[here.then_some("page")]
                rel=[external.then_some(NEW_TAB_REL)] {
                (picture)
                span.label { (side_words(label, cut)) }
            }
        }
    }
}

/// Whether the menu's words are cut into ransom-note letters: Punk with
/// its scene on (#478), as its Home name is.
fn cuts_menu(ui: &Ui) -> bool {
    ui.scene_set().is_some() && crate::theme::scene::cuts_letters(&ui.theme)
}

/// A menu item's words. Cut (Punk, #478), each letter is drawn as a scrap
/// of a different poster, and screen readers get the word whole: the
/// letters are hidden from them. Larger text, OpenDyslexic and high
/// contrast draw the letters plainly (themes/punk/scene.css,
/// theme::look).
fn side_words(words: &str, cut: bool) -> Markup {
    html! {
        @if cut {
            span.visually-hidden { (words) }
            span.ransom aria-hidden="true" {
                @for letter in words.chars() {
                    @if letter.is_whitespace() {
                        span.ransom-gap { (' ') }
                    } @else {
                        span.ransom-letter { (letter) }
                    }
                }
            }
        } @else {
            (words)
        }
    }
}

/// A menu item whose page waits for a machine's Ghostship: drawn like any
/// other item (no dimming or slanted words since 2026-12-03, because Ghostship
/// is optional), with the reason in its tooltip and read out after its name.
fn waiting_link(ui: &Ui, entry: &MenuEntry) -> Markup {
    let label = ui.t(menu_label(entry.item));
    let why = ui.t(Text::NavNeedsGhostship);
    html! {
        li {
            a.side-waits href=(entry.href) title=([label.as_ref(), ", ", why.as_ref()].concat())
                aria-current=[menu_item_here(ui, entry).then_some("page")] {
                (icon(menu_icon(entry.item)))
                span.label { (side_words(&label, cuts_menu(ui))) span.visually-hidden { (", ") (why) } }
            }
        }
    }
}

/// The sidebar: the person's own menu (Home, Dashboards, Status…), a
/// divider, the apps, sites and pages, then Settings at the bottom for
/// admins.
pub fn sidebar(ui: &Ui) -> Markup {
    let shell = &ui.shell;
    if !shell.signed_in() {
        return html! {};
    }
    // An item of the person's own menu that is the page shown is current,
    // instead of Settings.
    let on_menu_item = shell
        .menu
        .iter()
        .any(|entry| entry.shown && menu_item_here(ui, entry));
    let on_settings =
        shell.who == Who::Admin && is_in(ui, ADMIN_HOME) && !on_menu_item && !own_admin_page(ui);
    let cut = cuts_menu(ui);
    html! {
        nav #sidebar.sidebar aria-label=(ui.t(Text::NavLabel)) {
            a.icon-button.drawer-close href="#main" aria-label=(ui.t(Text::ShellCloseMenu)) {
                (icon("x"))
            }
            // The person's own menu (#324): the same items in every theme.
            @if shell.menu.iter().any(|entry| entry.shown) {
                ul.side-main {
                    @for entry in shell.menu.iter().filter(|entry| entry.shown) {
                        @if entry.waits_for_ghostship {
                            (waiting_link(ui, entry))
                        } @else {
                            (side_link(entry.href, &ui.t(menu_label(entry.item)), icon(menu_icon(entry.item)), menu_item_here(ui, entry), false, cut))
                        }
                    }
                }
            }
            @if !shell.items.is_empty() {
                @if is_default(ui) {
                    p.side-group #side-services { (ui.t(Text::NavServices)) }
                }
                ul.side-items aria-labelledby=[is_default(ui).then_some("side-services")] {
                    @for entry in shell.items.iter() {
                        (side_link(&entry.href, &entry.label, named_icon(ui, entry.kind, &entry.label, &entry.icon), is_here(ui, &entry.href), entry.external, cut))
                    }
                }
            }
            // Choosing what the menu holds is a setting, not a menu item
            // (2026-11-26): admins find it in Settings, members on Account.
            ul.side-bottom {
                li {
                    a href=(NOTIFICATIONS) title=(ui.t(Text::NotificationsLink)) aria-current=[is_in(ui, NOTIFICATIONS).then_some("page")] {
                        (icon("bell"))
                        span.label { (side_words(&ui.t(Text::NotificationsLink), cut)) }
                        @if shell.notifications_unread > 0 {
                            span.count aria-hidden="true" { (shell.notifications_unread) }
                            span.visually-hidden { ", " (ui.t(Text::NotificationsUnread { count: shell.notifications_unread })) }
                        }
                    }
                }
                @if shell.who == Who::Admin {
                    (side_link(ADMIN_HOME, &ui.t(Text::NavSettings), icon("settings"), on_settings, false, cut))
                }
            }
        }
        a.drawer-backdrop href="#main" tabindex="-1" aria-hidden="true" {}
    }
}

/// Whether a menu item's page is the one shown. Home is also `/home`, and
/// Dashboards covers each dashboard.
fn menu_item_here(ui: &Ui, entry: &MenuEntry) -> bool {
    match entry.item {
        MenuItem::Home => is_here(ui, HOME) || is_here(ui, crate::web::pages::common::HOME_BUILTIN),
        MenuItem::Dashboards => ["/dashboards", DASHBOARD]
            .iter()
            .any(|path| is_here(ui, path)),
        MenuItem::Status if entry.href == STATUS => is_here(ui, STATUS),
        _ => is_in(ui, entry.href),
    }
}

/// Whether the page is drawn in the Default theme. Only for how things look
/// (letter icons, group labels): never for which items are in the menu.
pub fn is_default(ui: &Ui) -> bool {
    &*ui.theme == crate::theme::builtin::STANDARD
}

/// `/admin` or anything under it.
/// Admin pages that aren't settings (2026-11-25): the uptime monitor and
/// the network map. They sit under `/admin` (main domain only, open during
/// maintenance) but without the settings menu, and the menu's own links
/// lead to them.
pub const OWN_ADMIN_PAGES: [&str; 2] = [ADMIN_MONITOR, ADMIN_NETWORK_MAP];

/// Whether this is one of [`OWN_ADMIN_PAGES`].
pub fn own_admin_page(ui: &Ui) -> bool {
    OWN_ADMIN_PAGES.iter().any(|path| is_in(ui, path))
}

pub fn is_in(ui: &Ui, path: &str) -> bool {
    let here = ui.here.split('?').next().unwrap_or("");
    here == path
        || here
            .strip_prefix(path)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Admin pages whose address isn't under their menu entry's.
const ALSO_UNDER: &[(&str, &str)] = &[
    (
        crate::web::pages::common::ADMIN_DASHBOARDS,
        crate::web::pages::common::ADMIN_DASHBOARD,
    ),
    (
        crate::web::pages::common::ADMIN_PAGES,
        crate::web::pages::common::ADMIN_PAGE,
    ),
    // Groups are part of Accounts.
    (
        crate::web::pages::common::ADMIN_USERS,
        crate::web::pages::common::ADMIN_GROUPS,
    ),
];

/// Is this settings-menu entry the page being shown?
pub fn settings_current(ui: &Ui, path: &str) -> bool {
    if path == ADMIN_HOME {
        return is_here(ui, ADMIN_HOME);
    }
    is_in(ui, path)
        || ALSO_UNDER
            .iter()
            .any(|(entry, other)| *entry == path && is_in(ui, other))
}

/// The address of a site's settings link: with `?site=` once there is more
/// than one site to choose from (the main site's too, so the links are all
/// the same shape).
fn site_href(ui: &Ui, path: &str, site: HubSiteId) -> String {
    if ui.shell.several_sites() {
        crate::web::site_scope::with_site(path, site)
    } else {
        path.to_string()
    }
}

/// A site's name line, then its domain and whether it is live, in words.
fn site_lines(ui: &Ui, site: &MenuSite) -> Markup {
    let status = if site.main {
        Some(Text::SiteMainWord)
    } else if !site.live {
        Some(Text::SiteNotLiveWord)
    } else {
        None
    };
    html! {
        span.site-name title=(site.name) { (site.name) }
        span.site-sub {
            @if !site.domain.is_empty() {
                span.site-domain title=(site.domain) { (site.domain) }
            }
            @if let Some(status) = status {
                span.site-status { (ui.t(status)) }
            }
        }
    }
}

/// The links of one site's settings group.
fn site_links(ui: &Ui, site: &MenuSite) -> Markup {
    html! {
        ul {
            @for (path, text, picture) in SITE_NAV {
                @let here = site.id == ui.shell.site && settings_current(ui, path);
                li {
                    a href=(site_href(ui, path, site.id)) aria-current=[here.then_some("page")] {
                        (icon(picture))
                        span.label { (link_words(ui, *text)) }
                    }
                }
            }
        }
    }
}

/// The "+" that goes to Add a site: a plain link, so it needs no script.
/// The "+ Add site" beside SITE (or SITES): words you can see, not a bare
/// "+" (#201), saying what it adds (#234). The words are the link's name,
/// so voice control users can say what they see (WCAG 2.5.3).
fn add_site_link(ui: &Ui) -> Markup {
    html! {
        a.site-add href=(ADMIN_HUB_SITE_NEW) {
            (icon("plus"))
            span.site-add-word { (ui.t(Text::SitesAddShort)) }
        }
    }
}

/// On a phone, one row above the chips says which site they are for: the
/// name and an "Add a site" button, or, with several sites, a menu to choose.
fn phone_site_row(ui: &Ui) -> Markup {
    let shell = &ui.shell;
    let Some(current) = shell.current_site() else {
        return html! {};
    };
    // Only above a site's own pages (and Overview): on pages every site
    // shares (Backups, Users) a site name there was noise (#234).
    let on_site_page = settings_current(ui, ADMIN_HOME)
        || SITE_NAV
            .iter()
            .any(|(path, _, _)| settings_current(ui, path));
    if !on_site_page {
        return html! {};
    }
    // The same page for another site, or its Details when this page is one
    // every site shares.
    let page = SITE_NAV
        .iter()
        .find(|(path, _, _)| settings_current(ui, path))
        .map_or(ADMIN_HUB_SITE, |(path, _, _)| *path);
    html! {
        div.site-row {
            @if shell.several_sites() {
                details.site-picker {
                    summary {
                        span.site-picker-label { (ui.t(Text::SitePickerLabel)) " " strong { (current.name) } }
                        (icon("chevron-down"))
                    }
                    ul {
                        @for site in shell.sites.iter() {
                            li {
                                a href=(site_href(ui, page, site.id)) aria-current=[(site.id == current.id).then_some("true")] {
                                    @if site.id == current.id { (icon("check")) }
                                    (site_lines(ui, site))
                                }
                            }
                        }
                        li {
                            a href=(ADMIN_HUB_SITE_NEW) { (icon("plus")) (ui.t(Text::SitesAddLabel)) }
                        }
                    }
                }
            } @else {
                span.site-row-name { (current.name) }
                // Only on Overview: on every other page it pushed the page
                // down for something rarely wanted there (#201).
                @if settings_current(ui, ADMIN_HOME) {
                    a.button-secondary href=(ADMIN_HUB_SITE_NEW) { (icon("plus")) (ui.t(Text::SitesAddLabel)) }
                }
            }
        }
    }
}

/// The settings menu: a column beside the page on wide screens, a scrolling
/// row of chips on phones. Built from the [`SITE_NAV`] list (once per site)
/// and the one [`ADMIN_NAV`] list.
///
/// One site: its name and a "+", then its pages, as before. Several: SITES
/// and a "+", then a group per site that folds (`<details>`; the one being
/// edited is always open, the others as this admin left them, remembered by
/// `shell.js`).
pub fn settings_menu(ui: &Ui) -> Markup {
    let shell = &ui.shell;
    html! {
        div.settings-side {
        (phone_site_row(ui))
        nav.settings-menu aria-label=(ui.t(Text::ShellSettingsMenuLabel)) data-fold-action=(ADMIN_HUB_SITE_FOLD) {
            ul.settings-top {
                li {
                    a href=(ADMIN_HOME) aria-current=[settings_current(ui, ADMIN_HOME).then_some("page")] {
                        (icon("settings"))
                        span.label { (ui.t(Text::NavAdminHome)) }
                    }
                }
            }
            @if shell.several_sites() {
                div.settings-group-row {
                    p.settings-group { (ui.t(Text::AdminGroupSites)) }
                    (add_site_link(ui))
                }
                @for site in shell.sites.iter() {
                    @let current = site.id == shell.site;
                    details.site-group.site-group-current[current] open[current || site.open] data-site=(site.id.get()) {
                        summary {
                            (icon("chevron-right"))
                            span.site-title { (site_lines(ui, site)) }
                        }
                        (site_links(ui, site))
                    }
                }
                // The chips for a phone: only the site being edited.
                @if let Some(current) = shell.current_site() {
                    div.site-chips { (site_links(ui, current)) }
                }
            } @else if let Some(only) = shell.current_site() {
                // "SITE" in the group style, the name itself in plain type:
                // in capitals it read as one more group, like SERVER (#234).
                div.settings-group-row {
                    p.settings-group { (ui.t(Text::SiteGroupLabel)) }
                    (add_site_link(ui))
                }
                p.site-current-name title=(only.name) { (only.name) }
                (site_links(ui, only))
            }
            @for (group, links) in ADMIN_NAV {
                p.settings-group { (ui.t(*group)) }
                ul {
                    @for (path, text, picture) in links.iter().filter(|(path, ..)| shown(&shell.features, path)) {
                        li {
                            a href=(path) aria-current=[settings_current(ui, path).then_some("page")] {
                                (icon(picture))
                                span.label { (link_words(ui, *text)) }
                                (unread_badge(ui, path))
                            }
                        }
                    }
                }
            }
        }
        }
    }
}

/// A settings link's words. The Tokens link says "Tolkiens" until it's
/// pointed at or reached with Tab, when it says "Tokens". Its accessible
/// name is "Tolkiens, Tokens": it holds the word on screen either way, so
/// someone using voice control can say what they see (WCAG 2.5.3; #201,
/// decided by Claude 2026-11-23, keeping X's joke).
pub fn link_words(ui: &Ui, text: Text) -> Markup {
    html! {
        @if text == Text::AdminTokensLink {
            span.swap-joke { (ui.t(text)) }
            span.swap-sep { ", " }
            span.swap-real { (ui.t(Text::AdminTokensLinkReal)) }
        } @else {
            (ui.t(text))
        }
    }
}

/// The number of unread Inbox messages after Inbox, and nothing when there
/// are none. The number is for the eye; screen readers hear "3 unread".
pub fn unread_badge(ui: &Ui, path: &str) -> Markup {
    let count = ui.shell.unread;
    html! {
        @if path == crate::web::pages::common::ADMIN_MESSAGES && count > 0 {
            span.count aria-hidden="true" { (count) }
            span.visually-hidden { ", " (ui.t(Text::InboxUnread { count })) }
        }
    }
}

/// The cookie that keeps a visitor's light/dark choice. It holds `light` or
/// `dark` and nothing else. Online, the name starts with `__Host-` (as the
/// login cookie's does), so another subdomain can't plant it.
pub fn mode_cookie_name(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::HomeNetworkOnly => "bs_mode",
        Exposure::Online => "__Host-bs_mode",
    }
}

/// The `Set-Cookie` text for a choice: `light` and `dark` are kept for a
/// year, and `auto` clears the cookie. Scripts can't read it, and online it
/// is only sent over HTTPS.
pub fn mode_cookie(exposure: Exposure, mode: ViewMode) -> String {
    let name = mode_cookie_name(exposure);
    let secure = match exposure {
        Exposure::HomeNetworkOnly => "",
        Exposure::Online => "; Secure",
    };
    match mode {
        ViewMode::Auto => format!("{name}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax{secure}"),
        _ => format!(
            "{name}={}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax{secure}",
            mode.word()
        ),
    }
}

/// What a request's cookie says. Anything but `light` or `dark` is ignored.
pub fn mode_from_cookie(value: Option<&str>) -> ViewMode {
    match value.and_then(ViewMode::from_word) {
        Some(mode @ (ViewMode::Light | ViewMode::Dark)) => mode,
        _ => ViewMode::Auto,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(who: Who) -> MenuContext {
        MenuContext {
            who,
            dashboards: false,
            features: crate::features::Features::default(),
            machines: true,
        }
    }

    #[test]
    fn cut_menu_words_read_whole() {
        // #478: Punk's menu letters are drawn one by one; screen readers
        // get the word whole and none of the letters.
        let cut = side_words("My films", true).into_string();
        assert!(cut.starts_with("<span class=\"visually-hidden\">My films</span>"));
        assert!(cut.contains("<span class=\"ransom\" aria-hidden=\"true\">"));
        assert_eq!(cut.matches("ransom-letter").count(), 7);
        assert_eq!(cut.matches("ransom-gap").count(), 1);
        let link = side_link("/x", "A&B", html! {}, false, false, true).into_string();
        assert!(link.contains("title=\"A&amp;B\""));
        assert!(link.contains("<span class=\"visually-hidden\">A&amp;B</span>"));
        assert_eq!(side_words("Status", false).into_string(), "Status");
    }

    #[test]
    fn with_no_machine_only_ghostships_pages_wait() {
        // 2026-11-28: what needs Ghostship is greyed until a machine is
        // added; everything else in the menu is drawn as usual.
        let none = MenuContext {
            machines: false,
            ..context(Who::Admin)
        };
        let all = crate::sidebar::personal::arrange(&[], true);
        let entries = menu_entries(&all, &none);
        assert!(!entries.is_empty());
        for entry in &entries {
            assert_eq!(
                entry.waits_for_ghostship,
                needs_ghostship(entry.item),
                "{:?}",
                entry.item
            );
        }
        assert!(entries.iter().any(|entry| entry.waits_for_ghostship));
        let paired = menu_entries(&all, &context(Who::Admin));
        assert!(paired.iter().all(|entry| !entry.waits_for_ghostship));
    }

    #[test]
    fn a_member_is_led_only_to_home_and_shared_dashboards() {
        // Whatever is on, a member's menu leads only to Home and (once a
        // board is shared) Dashboards (2026-11-28).
        let everything = MenuContext {
            dashboards: true,
            features: crate::features::Features::ALL,
            ..context(Who::Member)
        };
        for item in MenuItem::ALL {
            let target = menu_target(item, &everything);
            match item {
                MenuItem::Home => assert_eq!(target, Some(HOME)),
                MenuItem::Dashboards => assert_eq!(target, Some(DASHBOARDS)),
                _ => assert_eq!(target, None, "{item:?}"),
            }
        }
        // Dashboards are for admins (2026-11-26): a member is led there
        // only once a board is shared with them.
        assert_eq!(
            menu_target(MenuItem::Dashboards, &context(Who::Member)),
            None
        );
        let shared = MenuContext {
            dashboards: true,
            ..context(Who::Member)
        };
        assert_eq!(menu_target(MenuItem::Dashboards, &shared), Some(DASHBOARDS));
        // Not in a member's menu until they add it.
        let menu = crate::sidebar::personal::arrange(&[], false);
        let entries = menu_entries(&menu, &shared);
        let dashboards = entries
            .iter()
            .find(|entry| entry.item == MenuItem::Dashboards);
        assert_eq!(dashboards.map(|entry| entry.shown), Some(false));
    }

    #[test]
    fn an_admin_is_led_to_every_item() {
        let at = context(Who::Admin);
        assert_eq!(menu_target(MenuItem::Status, &at), Some(ADMIN_MONITOR));
        assert_eq!(menu_target(MenuItem::Network, &at), Some(ADMIN_NETWORK_MAP));
        assert_eq!(menu_target(MenuItem::Machines, &at), Some(MACHINES));
        assert_eq!(menu_target(MenuItem::Dashboards, &at), Some(DASHBOARDS));
        assert_eq!(menu_target(MenuItem::Containers, &at), Some(CONTAINERS));
        // Security leads nowhere while its feature is off.
        assert_eq!(menu_target(MenuItem::Security, &at), None);
        let on = MenuContext {
            features: crate::features::Features::ALL,
            ..at
        };
        assert_eq!(menu_target(MenuItem::Security, &on), Some(ADMIN_SECURITY));
        let all = crate::sidebar::personal::arrange(&[], true);
        assert_eq!(menu_entries(&all, &on).len(), MenuItem::ALL.len());
        assert_eq!(menu_entries(&all, &at).len(), MenuItem::ALL.len() - 1);
    }

    #[test]
    fn items_that_lead_nowhere_are_left_out_hidden_ones_kept() {
        let mut menu = crate::sidebar::personal::arrange(&[], false);
        menu[0].shown = false;
        let entries = menu_entries(&menu, &context(Who::Member));
        let items: Vec<MenuItem> = entries.iter().map(|entry| entry.item).collect();
        assert_eq!(items, [MenuItem::Home]);
        assert!(!entries[0].shown);
    }

    #[test]
    fn only_light_and_dark_are_taken_from_a_cookie() {
        assert_eq!(mode_from_cookie(Some("dark")), ViewMode::Dark);
        assert_eq!(mode_from_cookie(Some("light")), ViewMode::Light);
        assert_eq!(mode_from_cookie(Some("auto")), ViewMode::Auto);
        assert_eq!(mode_from_cookie(Some("\"><script>")), ViewMode::Auto);
        assert_eq!(mode_from_cookie(None), ViewMode::Auto);
    }

    #[test]
    fn auto_clears_the_cookie() {
        let home = Exposure::HomeNetworkOnly;
        assert!(mode_cookie(home, ViewMode::Auto).contains("Max-Age=0"));
        let kept = mode_cookie(home, ViewMode::Dark);
        assert!(kept.starts_with("bs_mode=dark;"));
        assert!(kept.contains("HttpOnly") && !kept.contains("Secure"));
    }

    #[test]
    fn online_the_cookie_is_host_locked_and_secure() {
        let kept = mode_cookie(Exposure::Online, ViewMode::Light);
        assert!(kept.starts_with("__Host-bs_mode=light; Path=/;"), "{kept}");
        assert!(
            kept.contains("HttpOnly") && kept.contains("; Secure"),
            "{kept}"
        );
        assert!(!kept.contains("Domain"));
        assert_eq!(mode_cookie_name(Exposure::Online), "__Host-bs_mode");
    }
}
