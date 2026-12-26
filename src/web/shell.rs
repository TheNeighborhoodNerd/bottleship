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
use crate::machines::reach::GhostshipReach;
use crate::notifications::Notification;
use crate::sidebar::personal::{MenuChoice, MenuItem, PersonalMenu};
use crate::sidebar::{Candidate, Entry, Icon, Kind, Sidebar, assemble};
use crate::web::AppState;
use crate::web::assets::{BRAND_ICON_PATH, SPRITE_PATH};
use crate::web::pages::common::{
    ACCOUNT, ACCOUNT_COLOURS, ADMIN_ACTIVITY, ADMIN_ACTIVITY_ALERTS, ADMIN_HOME, ADMIN_HUB_SITE,
    ADMIN_HUB_SITE_FOLD, ADMIN_HUB_SITE_NEW, ADMIN_MAP, ADMIN_MONITOR, ADMIN_NAV,
    ADMIN_NETWORK_MAP, ADMIN_SECURITY, ADMIN_VISITS, CONTAINERS, DASHBOARD, DASHBOARDS, HOME,
    MACHINES, NOTIFICATIONS_DELETE, NOTIFICATIONS_DELETE_READ, NOTIFICATIONS_LATEST,
    NOTIFICATIONS_READ, NOTIFICATIONS_READ_ALL, SEARCH, SEARCH_JSON, SIGN_IN, SIGN_OUT, SITE_NAV,
    STATUS, current, shown, sign_in_then,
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
    /// The Containers section's own menu is folded to its icons, as this
    /// browser last left it (a small cookie, so no one has to be signed in
    /// to a setting for it).
    pub section_folded: bool,
    /// The Containers side menu for a container page whose address is
    /// elsewhere (`None` on every other page).
    pub beside: Option<crate::web::pages::containers_section::Beside>,
    /// How the Logs screen shows its lines, as this browser last left it (also a cookie).
    pub logs_view: crate::web::logs_view::LogsView,
    /// Pages and subdomains in the top bar, as this person chose (on by default).
    pub top_tabs: bool,
    /// This person's quick-access pages (#324), in their order: every item
    /// that leads somewhere for them, shown or not. The same in every theme.
    pub menu: Arc<[MenuEntry]>,
    pub items: Arc<[Entry]>,
    /// Inbox messages not read yet, spam not counted (admins only).
    pub unread: i64,
    /// Notifications not read yet (#323), for everyone signed in.
    pub notifications_unread: i64,
    /// The newest notification's id and time as the page was drawn: the sound
    /// is only for ones after it (#587).
    pub notifications_latest: (i64, i64),
    /// The person's sound for new alerts.
    pub alert_sound: bool,
    /// The bell's page of notifications (A1, UI overhaul): the view in
    /// [`Shell::bell_view`]. The bell holds every alert (2026-12-18).
    pub bell: Arc<[crate::notifications::Notification]>,
    /// Which list the bell shows.
    pub bell_view: BellView,
    /// Whether the page was asked for with the bell open (`?bell=`).
    pub bell_open: bool,
    /// The oldest id shown, when older ones remain (for "Older").
    pub bell_older: Option<i64>,
    /// Status checks that are down (admins only): Status turns red with the count.
    pub monitors_down: usize,
    /// Reports assigned to this admin and not finished (#518), for the menu.
    pub reports_mine: i64,
    /// The site whose settings this admin page shows (step 48a): the one in
    /// `?site=`, or the main site when that is missing or unknown.
    pub site: HubSiteId,
    /// The hub's sites, for the settings menu (admins only).
    pub sites: Arc<[MenuSite]>,
    /// Which optional features are on (#301), read once per request.
    pub features: crate::features::Features,
    /// What paired machines let Bottleship show (stage 3), read once per
    /// request: admins only; members get [`GhostshipReach::ALL`], as they are
    /// never offered Ghostship's pages.
    pub ghostship: GhostshipReach,
    /// Someone is signed in, but this page is drawn without the frame (the
    /// invite pages): the top bar must not offer them "Sign in".
    pub signed_in_plain: bool,
}

/// One item of a person's own menu, with where it leads for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuEntry {
    pub item: MenuItem,
    pub href: &'static str,
    /// In the sidebar (the person may hide it under Menubar).
    pub shown: bool,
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
    /// What paired machines let Bottleship show: Ghostship's pages stay
    /// out of the menu until a machine gives them (2026-12-12).
    pub ghostship: GhostshipReach,
}

/// Where `item` leads for this person, or `None` if nowhere: then it isn't
/// drawn or offered. Each item's address is chosen here from the role and
/// what is on. Everything but Dashboards is admin only
/// (2026-11-28): members get no host, machine or uptime pages from the
/// menu. The page's own guard
/// still decides; this only keeps the menu from offering a closed door.
pub fn menu_target(item: MenuItem, at: &MenuContext) -> Option<&'static str> {
    let admin = at.who == Who::Admin;
    match item {
        MenuItem::Dashboards => (admin || at.dashboards).then_some(DASHBOARDS),
        // Admin only (2026-11-28): members see uptime only where an admin
        // puts it on a page, never from the menu.
        MenuItem::Status => admin.then_some(ADMIN_MONITOR),
        // 2026-12-18: Network needs Ghostship; Status works
        // without it. So Network waits for a paired machine too.
        MenuItem::Network => (admin && at.ghostship.paired).then_some(ADMIN_NETWORK_MAP),
        // 2026-12-12: features that depend on Ghostship don't show
        // up until a machine is paired. Choices are filtered, never rewritten, so
        // a saved place comes back with the first paired machine.
        MenuItem::Machines => (admin && at.ghostship.paired).then_some(MACHINES),
        // Every container on every host: waits for a host that allows it.
        MenuItem::Containers => (admin && at.ghostship.allows("containers")).then_some(CONTAINERS),
        // Activity needs no Ghostship: it shows from the first day, for
        // admins only (2026-12-18: a menubar feature). Its tabs are the
        // log, the visitor counts and the visitor map.
        MenuItem::Activity => admin.then_some(ADMIN_ACTIVITY),
        // Its page is filled only by Suricata, through Ghostship.
        MenuItem::Security => (admin && at.features.security && at.ghostship.allows("suricata"))
            .then_some(ADMIN_SECURITY),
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
            })
        })
        .collect()
}

/// An item's words.
pub fn menu_label(item: MenuItem) -> Text {
    match item {
        MenuItem::Dashboards => Text::NavDashboards,
        MenuItem::Status => Text::NavStatus,
        MenuItem::Network => Text::NavNetwork,
        MenuItem::Machines => Text::NavMachines,
        MenuItem::Containers => Text::NavContainers,
        MenuItem::Activity => Text::NavActivity,
        MenuItem::Security => Text::NavSecurity,
    }
}

/// An item's icon in the sprite.
pub fn menu_icon(item: MenuItem) -> &'static str {
    match item {
        MenuItem::Dashboards => "layout-dashboard",
        MenuItem::Status => "activity",
        MenuItem::Network => "network",
        MenuItem::Machines => "server",
        MenuItem::Containers => "box",
        MenuItem::Activity => "history",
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
        // A full-screen HTML page is a landing page (Sign in, Welcome): it
        // has no menu of its own to come back from, so it is never offered
        // in the menu or the top strip. Sign-in lives under the account.
        if !page.draft && !(page.html && !page.framed) {
            found.push(Candidate {
                kind: Kind::Page,
                target: page.id.get(),
                name: page.title,
                href: format!("{}{}", crate::web::pages::common::PAGE_PREFIX, page.slug),
                icon: None,
            });
        }
    }
    for site in state.sites().in_hub_site(site).menu(viewer).await? {
        found.push(Candidate {
            kind: Kind::Site,
            target: site.id,
            href: site_link(reach, &site.address),
            name: site.address,
            icon: None,
        });
    }
    // Apps live at their own address behind Caddy, so there is only
    // somewhere to open them once Bottleship is online.
    if reach.online {
        let mut icons = state
            .db
            .read(move |db| crate::sidebar::borrowed_app_icons(db, site))
            .await
            .map_err(AuthError::Db)?;
        for app in state.apps().in_site(site).list().await? {
            if may_see(&app.access.visibility(), viewer) && (!app.home_only || reach.at_home) {
                found.push(Candidate {
                    kind: Kind::App,
                    target: app.id.get(),
                    href: site_link(reach, &app.address),
                    name: app.name,
                    icon: icons.remove(&app.id.get()),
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
    asked_bell: Option<&str>,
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
    let ghostship = if who == Who::Admin {
        state
            .db
            .read(crate::machines::reach::read)
            .await
            .map_err(AuthError::Db)?
    } else {
        GhostshipReach::ALL
    };
    let menu = menu_entries(
        &choices,
        &MenuContext {
            who,
            dashboards,
            features,
            ghostship,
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
    let (notifications_unread, notifications_latest) = state
        .db
        .read(move |db| {
            Ok((
                crate::notifications::unread_count(db, account, admin)?,
                crate::notifications::latest(db, account, admin)?,
            ))
        })
        .await
        .map_err(AuthError::Db)?;
    // The bell's list: as asked (`?bell=`), else the new ones, or every one
    // when nothing is new.
    let asked_view = asked_bell.and_then(BellView::parse);
    let bell_view = asked_view.unwrap_or(if notifications_unread > 0 {
        BellView::New(None)
    } else {
        BellView::All(None)
    });
    let (unread_only, before) = match bell_view {
        BellView::New(before) => (true, before),
        BellView::All(before) => (false, before),
    };
    let (bell, bell_more) = state
        .db
        .read(move |db| {
            crate::notifications::page(
                db,
                account,
                admin,
                before,
                unread_only,
                crate::notifications::PER_PAGE,
            )
        })
        .await
        .map_err(AuthError::Db)?;
    // Both lists go back a page at a time.
    let bell_older = bell_more.then(|| bell.last().map(|row| row.id)).flatten();
    let monitors_down = if who == Who::Admin {
        state
            .db
            .read(crate::uptime::down_count)
            .await
            .map_err(AuthError::Db)?
    } else {
        0
    };
    let reports_mine = if who == Who::Admin {
        state
            .db
            .read(move |db| crate::reports::inbox::mine_count(db, account))
            .await
            .map_err(AuthError::Db)?
    } else {
        0
    };
    let (site, sites) = if who == Who::Admin {
        let all = state.hub_sites().list().await?;
        let chosen = crate::hub_site::chosen(&all, asked_site);
        let folds = state.hub_sites().folds(session.account_id().get()).await?;
        let served = state.hub_sites().served().await?;
        let menu: Vec<MenuSite> = all
            .iter()
            .map(|site| MenuSite {
                id: site.id,
                name: site.name.as_str().into(),
                domain: site.domain.as_str().into(),
                main: site.is_main(),
                live: HubSite::is_live(site, &served),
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
        notifications_latest,
        alert_sound: prefs.alert_sound,
        bell: bell.into(),
        bell_view,
        bell_open: asked_view.is_some(),
        bell_older,
        monitors_down,
        reports_mine,
        site,
        sites: sites.into(),
        features,
        ghostship,
        username: username.into(),
        mode: prefs.mode,
        folded: prefs.folded,
        top_tabs: prefs.top_tabs,
        menu: menu.into(),
        items: assemble(&found, &rows, &viewer).into(),
        signed_in_plain: false,
        section_folded: false,
        beside: None,
        logs_view: crate::web::logs_view::LogsView::default(),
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
    let source = match icon_of {
        Icon::Ui(name) => return icon(name),
        Icon::Selfhst(slug) => format!("/icon/selfhst/{slug}"),
        Icon::Upload(id) => format!("/icon/upload/{id}"),
    };
    html! {
        // Too dark for a dark page: with its light copy, as on a dashboard.
        @if crate::icons::tone::is_dark(&icon_of.word()) {
            span.item-icon.two-tone {
                img src=(source) alt="" width="20" height="20";
                img src=([source.as_str(), "?tone=light"].concat()) alt="" width="20" height="20";
            }
        } @else {
            img.item-icon src=(source) alt="" width="20" height="20";
        }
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
    html! {
        header.site-header {
            @if shell.signed_in() {
                a.icon-button.menu-open href="#sidebar" aria-label=(ui.t(Text::ShellOpenMenu)) {
                    (icon("menu"))
                }
            }
            // With the menu open on a wide screen, the logo is drawn at the
            // menu's top instead (G2) and CSS hides this copy.
            (brand_link(ui))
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
                    (bell(ui))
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
                } @else if !ui.shell.signed_in_plain && ui.here.split('?').next() != Some(SIGN_IN) {
                    // Not on the sign-in page itself: its own button leads.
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
    let sets = ui.sets();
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

/// Which list the bell shows (2026-12-18: the bell holds every alert;
/// there is no Alerts page). Asked for with `?bell=` on any page: `new`
/// or `all`, and a page further back as `new-<id>` or `<id>` (the ones
/// older than that id).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BellView {
    /// The unread ones, newest first, older than the id if there is one.
    New(Option<i64>),
    /// Every one, newest first, older than the id if there is one.
    All(Option<i64>),
}

impl Default for BellView {
    fn default() -> Self {
        Self::New(None)
    }
}

impl BellView {
    pub fn parse(word: &str) -> Option<Self> {
        let id = |digits: &str| digits.parse::<i64>().ok().filter(|id| *id > 0);
        match word {
            "new" => Some(Self::New(None)),
            "all" => Some(Self::All(None)),
            _ => match word.strip_prefix("new-") {
                Some(digits) => id(digits).map(|id| Self::New(Some(id))),
                None => id(word).map(|id| Self::All(Some(id))),
            },
        }
    }

    pub fn word(self) -> String {
        match self {
            Self::New(None) => "new".to_string(),
            Self::New(Some(id)) => ["new-", &id.to_string()].concat(),
            Self::All(None) => "all".to_string(),
            Self::All(Some(id)) => id.to_string(),
        }
    }

    pub fn is_new(self) -> bool {
        matches!(self, Self::New(_))
    }

    /// The same list's first page.
    pub fn newest(self) -> Self {
        match self {
            Self::New(_) => Self::New(None),
            Self::All(_) => Self::All(None),
        }
    }

    /// The same list, the ones older than `id`.
    pub fn older(self, id: i64) -> Self {
        match self {
            Self::New(_) => Self::New(Some(id)),
            Self::All(_) => Self::All(Some(id)),
        }
    }

    /// Whether this is a page further back (so "Newest" is offered).
    pub fn is_back(self) -> bool {
        matches!(self, Self::New(Some(_)) | Self::All(Some(_)))
    }
}

/// This page's address with the bell asked for as `word`: the page's own
/// query kept, any earlier `bell=` replaced.
///
/// Only a path on this server is kept: the address a page was asked for is
/// anyone's to write (a 404 for `//evil.example/x` must not link there), so
/// anything else becomes Home.
pub fn bell_link(here: &str, word: &str) -> String {
    let here = crate::web::pages::common::next_page(here).unwrap_or_else(|| HOME.to_string());
    let (path, query) = here.split_once('?').unwrap_or((here.as_str(), ""));
    let pair = ["bell=", word].concat();
    let mut kept: Vec<&str> = query
        .split('&')
        .filter(|part| !part.is_empty() && !part.starts_with("bell="))
        .collect();
    kept.push(&pair);
    [path, "?", &kept.join("&")].concat()
}

/// The site's logo and name, linking Home: in the top bar, and at the top of
/// the open menu on wide screens (G2). CSS shows one of the two.
fn brand_link(ui: &Ui) -> Markup {
    html! {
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
    }
}

/// The button that folds the menu to icons and opens it again, in the menu's
/// top corner beside the logo (G2). On a board the menu is always folded
/// when the page opens; there shell.js opens and folds it without saving.
fn fold_form(ui: &Ui) -> Markup {
    let folded = ui.shell.folded || is_here(ui, crate::web::pages::common::DASHBOARD);
    html! {
        form.fold-form method="post" action=(ACCOUNT_VIEW) novalidate {
            input type="hidden" name="fold" value=(if ui.shell.folded { "0" } else { "1" });
            input type="hidden" name="back" value=(&*ui.here);
            button.icon-button type="submit"
                aria-label=(ui.t(if folded { Text::ShellUnfoldMenu } else { Text::ShellFoldMenu }))
                data-other-label=(ui.t(if folded { Text::ShellFoldMenu } else { Text::ShellUnfoldMenu })) {
                (icon("panel-left"))
            }
        }
    }
}

/// The bell by the account button (A1): the count of unread alerts, and a
/// drop-down that holds every alert (2026-12-18; there is no Alerts
/// page): New and All, the same title on a page grouped into one line, a
/// page at a time with Older and Newest, and each one marked read or
/// deleted in place. Opening it marks nothing read. An alert about
/// something on this server opens it; one with no page of its own links
/// nowhere (2026-12-15). Every form comes back to this page, the bell
/// open on the same list.
fn bell(ui: &Ui) -> Markup {
    let shell = &ui.shell;
    let unread = shell.notifications_unread;
    let view = shell.bell_view;
    let admin = shell.who == Who::Admin;
    let back = bell_link(&ui.here, &view.word());
    // Grouped by title, newest first, keeping the order they came in.
    let mut groups: Vec<(&Notification, Vec<&Notification>)> = Vec::new();
    for row in shell.bell.iter() {
        match groups
            .iter_mut()
            .find(|(first, _)| first.title == row.title)
        {
            Some((_, rows)) => rows.push(row),
            None => groups.push((row, vec![row])),
        }
    }
    let ids_of = |rows: &[&Notification]| {
        let ids: Vec<String> = rows.iter().map(|row| row.id.to_string()).collect();
        ids.join(",")
    };
    let counted = |text: Text, count: usize| ui.t(text).replace("{n}", &count.to_string());
    html! {
        details.bell-menu #bell open[shell.bell_open]
            data-latest=(shell.notifications_latest.0)
            data-latest-at=(shell.notifications_latest.1)
            data-watch=(NOTIFICATIONS_LATEST) {
            summary.icon-button aria-label=(if unread > 0 { ui.t(Text::BellUnread { count: unread }) } else { ui.t(Text::BellLabel) }) {
                (icon("bell"))
                @if unread > 0 {
                    span.bell-count aria-hidden="true" { (unread) }
                    span.visually-hidden { ", " (ui.t(Text::NotificationsUnread { count: unread })) }
                }
            }
            div.bell-panel {
                div.bell-head {
                    strong { (ui.t(Text::BellLabel)) }
                    span.bell-head-acts {
                        // Picking several needs the script, which shows it.
                        @if !groups.is_empty() {
                            button.bell-read.bell-pick type="button" hidden
                                data-done=(ui.t(Text::BellSelectDone)) {
                                (ui.t(Text::BellSelect))
                            }
                        }
                        @if unread > 0 {
                            form method="post" action=(NOTIFICATIONS_READ_ALL) {
                                input type="hidden" name="back" value=(back);
                                button.bell-read type="submit" { (ui.t(Text::BellMarkAllRead)) }
                            }
                        }
                        form method="post" action=(NOTIFICATIONS_DELETE_READ) {
                            input type="hidden" name="back" value=(back);
                            button.bell-read.bell-quiet type="submit" { (ui.t(Text::BellDeleteRead)) }
                        }
                    }
                }
                nav.bell-tabs aria-label=(ui.t(Text::BellTabsLabel)) {
                    a href=(bell_link(&ui.here, "new")) aria-current=[view.is_new().then_some("true")] {
                        (ui.t(Text::BellTabNew)) " " span.bell-tab-count { (unread) }
                    }
                    a href=(bell_link(&ui.here, "all")) aria-current=[(!view.is_new()).then_some("true")] {
                        (ui.t(Text::BellTabAll))
                    }
                    // The whole messages are on Activity → Alerts (#619), an
                    // admin's page.
                    @if admin {
                        a.bell-all href=(ADMIN_ACTIVITY_ALERTS) { (ui.t(Text::BellSeeAll)) }
                    }
                }
                @if groups.is_empty() {
                    p.bell-none { (ui.t(if view.is_new() { Text::BellNothingNew } else { Text::BellNone })) }
                } @else {
                    ul.bell-list {
                        @for (row, rows) in &groups {
                            @let ids = ids_of(rows);
                            @let any_unread = rows.iter().any(|row| row.unread);
                            // "Your access ends" and a new sign-in wrap: their
                            // reader is a member, who has only the bell.
                            @let ends = [
                                crate::notifications::ACCESS_ENDS,
                                crate::notifications::OWN_SIGN_IN,
                            ]
                            .contains(&row.kind.as_str());
                            li class=[match (any_unread, ends) {
                                (true, true) => Some("bell-new bell-ends"),
                                (true, false) => Some("bell-new"),
                                (false, true) => Some("bell-ends"),
                                (false, false) => None,
                            }] {
                                input.bell-tick type="checkbox" hidden
                                    data-ids=(ids) data-count=(rows.len())
                                    aria-label=([ui.t(Text::BellSelect).as_ref(), " ", row.title.as_str()].concat());
                                (bell_words(ui, rows))
                                (bell_whole(ui, rows))
                                div.bell-acts {
                                    @if any_unread {
                                        form method="post" action=(NOTIFICATIONS_READ) {
                                            input type="hidden" name="ids" value=(ids);
                                            input type="hidden" name="back" value=(back);
                                            button.bell-read type="submit" {
                                                (ui.t(Text::BellMarkRead))
                                                span.visually-hidden { " " (ui.t(Text::ForName)) " " (row.title) }
                                            }
                                        }
                                    }
                                    @let delete = html! {
                                        input type="hidden" name="ids" value=(ids);
                                        input type="hidden" name="back" value=(back);
                                        button.bell-read.bell-quiet type="submit" {
                                            (ui.t(Text::BellDelete))
                                            span.visually-hidden { " " (ui.t(Text::ForName)) " " (row.title) }
                                        }
                                    };
                                    @if rows.len() > 1 {
                                        // Several at once: asked first, with or without the script.
                                        details.bell-sure {
                                            summary.bell-read.bell-quiet {
                                                (counted(Text::BellPickDeleteMany, rows.len()))
                                                span.visually-hidden { " " (ui.t(Text::ForName)) " " (row.title) }
                                            }
                                            form method="post" action=(NOTIFICATIONS_DELETE) {
                                                strong { (counted(Text::BellPickSureMany, rows.len())) }
                                                (delete)
                                            }
                                        }
                                    } @else {
                                        form method="post" action=(NOTIFICATIONS_DELETE) { (delete) }
                                    }
                                }
                            }
                        }
                    }
                }
                @if view.is_back() || shell.bell_older.is_some() {
                    p.bell-pages {
                        @if view.is_back() {
                            a href=(bell_link(&ui.here, &view.newest().word())) { (ui.t(Text::BellNewest)) }
                        }
                        @if let Some(older) = shell.bell_older {
                            a href=(bell_link(&ui.here, &view.older(older).word())) { (ui.t(Text::BellOlder)) }
                        }
                    }
                }
                @if !groups.is_empty() {
                    (bell_pick_bar(ui, &back))
                }
                // A sound needs the script too.
                form.bell-sound method="post" action=(ACCOUNT_VIEW) hidden {
                    label {
                        input type="checkbox" name="sound" value="1" checked[shell.alert_sound];
                        " " (ui.t(Text::BellSound))
                    }
                    button.bell-read type="button" { (ui.t(Text::BellSoundHear)) }
                }
            }
        }
    }
}

/// The different things a bell line is about, newest first, each with the
/// page it opens.
fn bell_things(rows: &[&Notification]) -> Vec<(String, Option<String>)> {
    use crate::web::pages::common::next_page;
    let mut names: Vec<(String, Option<String>)> = Vec::new();
    for row in rows {
        let mut name = row.name();
        if name.is_empty() {
            // A message that says it all ("Pi restarted at 03:12.") names its
            // app or host itself.
            name = row.parts().1.lines().next().unwrap_or_default().to_string();
        }
        if name.is_empty() {
            continue;
        }
        let open = next_page(&row.link);
        // What opens the same page is one thing, whatever was said about it,
        // and two hosts or apps of the same name are two. An alert that opens
        // nothing is told apart by its words.
        match names.iter_mut().find(|(known, to)| match (to, &open) {
            (Some(to), Some(open)) => to == open,
            _ => *known == name,
        }) {
            Some((_, to)) => *to = to.take().or(open),
            None => names.push((name, open)),
        }
    }
    names
}

/// One line of the bell, or of a dashboard's own alerts: `rows` are the
/// alerts with this title, newest first. What it is about comes before what
/// is said about it, so a cut line still names it (2026-12-25). One alert,
/// or several about one thing, opens that; several things are all named (or
/// told, when the message says it all), each opening its own.
pub(crate) fn bell_words(ui: &Ui, rows: &[&Notification]) -> Markup {
    use crate::web::pages::common::next_page;
    let Some(newest) = rows.first() else {
        return html! {};
    };
    let names = bell_things(rows);
    let whole = crate::web::clock::Moment::in_zone(newest.created_at, &ui.time_zone);
    let when = crate::web::clock::short(newest.created_at, crate::web::now(), &ui.time_zone);
    let (about, message) = newest.parts();
    let several = names.len() > 1;
    // Cut only now: two long messages may begin alike. The fold has them whole.
    let shown: Vec<(String, Option<String>)> = names
        .into_iter()
        .map(|(name, open)| (crate::notifications::timeline::short(&name), open))
        .collect();
    let words = html! {
        span.bell-title {
            (newest.title)
            @if rows.len() > 1 { " " span.bell-times { (ui.t(Text::BellTimes { count: rows.len() })) } }
        }
        time.bell-when datetime=(whole.machine) title=(whole.shown) { (when) }
        @if several {
            span.bell-body.bell-names {
                @for (place, (name, open)) in shown.iter().enumerate() {
                    @if place > 0 {
                        @if shown[place - 1].0.ends_with(['.', '!', '?']) { " " } @else { ", " }
                    }
                    @match open {
                        Some(open) => a href=(open) { (name) },
                        None => (name),
                    }
                }
            }
        } @else if about.is_empty() {
            span.bell-body { (message) }
        } @else {
            span.bell-body {
                span.bell-about { (about) }
                @if !message.is_empty() {
                    @if !about.ends_with(['.', '!', '?']) { "." }
                    " " (message)
                }
            }
        }
    };
    html! {
        @match next_page(&newest.link).filter(|_| !several) {
            Some(open) => a href=(open) { (words) },
            None => div.bell-item { (words) },
        }
    }
}

/// A message this long may be cut at a line's two lines, on some width or text size; a shorter
/// one isn't. The narrowest is an Alerts item one cell wide, which cuts from about 55.
const MAY_BE_CUT: usize = 40;

/// The whole of what a bell line says, behind the fold Activity, Alerts has, where the line
/// doesn't show it all (#616). A line shared by several things shows their names, and one shared
/// by different messages shows the newest: both keep the fold. One message alone is on its line,
/// so there the fold is only for a cut one: shell.js hides it (`data-if-cut`) where it isn't.
pub(crate) fn bell_whole(ui: &Ui, rows: &[&Notification]) -> Markup {
    use crate::notifications::timeline::words;
    let mut said: Vec<String> = Vec::new();
    for row in rows {
        let (about, message) = row.parts();
        if message.is_empty() {
            continue;
        }
        let whole = if about.is_empty() {
            message
        } else if about.ends_with(['.', '!', '?']) {
            [about.as_str(), " ", message.as_str()].concat()
        } else {
            [about.as_str(), ". ", message.as_str()].concat()
        };
        if !said.contains(&whole) {
            said.push(whole);
        }
    }
    let Some(first) = said.first() else {
        return html! {};
    };
    let hides = bell_things(rows).len() > 1 || said.len() > 1;
    if !hides && first.chars().count() <= MAY_BE_CUT {
        return html! {};
    }
    let title = rows.first().map_or("", |row| row.title.as_str());
    html! {
        details.alerts-said.bell-whole data-if-cut[!hides] {
            summary {
                (if said.len() > 1 { words::WHOLE_MESSAGES } else { words::WHOLE_MESSAGE })
                span.visually-hidden { " " (ui.t(Text::ForName)) " " (title) }
            }
            @for whole in &said { p { (whole) } }
        }
    }
}

/// The bar under the list while several alerts are being picked (#587):
/// delete them, after being asked. It posts to the same place as one line's
/// Delete; shell.js fills in the ids and the counts.
pub(crate) fn bell_pick_bar(ui: &Ui, back: &str) -> Markup {
    html! {
        form.bell-pick-bar method="post" action=(NOTIFICATIONS_DELETE) hidden {
            input type="hidden" name="ids" value="";
            input type="hidden" name="back" value=(back);
            div.bell-pick-choose {
                button.bell-read.bell-pick-all type="button" data-none=(ui.t(Text::BellSelectNone)) {
                    (ui.t(Text::BellSelectAll))
                }
                button.button.bell-pick-ask type="button" disabled
                    data-many=(ui.t(Text::BellPickDeleteMany)) {
                    (ui.t(Text::BellPickDelete))
                }
            }
            div.bell-pick-sure hidden {
                strong tabindex="-1" data-one=(ui.t(Text::BellPickSureOne))
                    data-many=(ui.t(Text::BellPickSureMany)) {}
                span {
                    button.button.button-secondary.bell-pick-keep type="button" { (ui.t(Text::BellPickKeep)) }
                    button.button type="submit" { (ui.t(Text::BellDelete)) }
                }
            }
        }
    }
}

/// The picture beside the name: the admin's icon, or Bottleship's own mark
/// (the mark from the website, 1162 by 668).
fn brand_picture(ui: &Ui) -> Markup {
    html! {
        @match ui.icon_version {
            Some(version) => {
                img.brand-icon src=(format!("{FAVICON_PATH}?v={version}")) alt="" width="28" height="28";
            }
            None => {
                img.brand-icon.brand-mark src=(BRAND_ICON_PATH) alt="" width="49" height="28";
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
    side_link_in(href, label, picture, here, external, cut, false)
}

/// [`side_link`], optionally for the phone drawer only (`drawer_only`): the
/// item is also in the top bar's strip, and CSS shows only one copy.
fn side_link_in(
    href: &str,
    label: &str,
    picture: Markup,
    here: bool,
    external: bool,
    cut: bool,
    drawer_only: bool,
) -> Markup {
    let link = html! {
        a href=(href) title=(label) aria-current=[here.then_some("page")]
            rel=[external.then_some(NEW_TAB_REL)] {
            (picture)
            span.label { (side_words(label, cut)) }
        }
    };
    // A plain `li`: a class toggle left off would still print `class=""`.
    if drawer_only {
        html! { li.drawer-only { (link) } }
    } else {
        html! { li { (link) } }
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
/// contrast draw the letters plainly (the Punk theme's `scene.css`,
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

/// The sidebar: the person's own menu (Dashboards, Status…), a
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
    let strip = strip_items(ui);
    html! {
        nav #sidebar.sidebar aria-label=(ui.t(Text::NavLabel)) {
            a.icon-button.drawer-close href="#main" aria-label=(ui.t(Text::ShellCloseMenu)) {
                (icon("x"))
            }
            // G2: the logo at the menu's top, the fold button in its corner.
            div.side-head {
                (brand_link(ui))
                (fold_form(ui))
            }
            // The person's own menu (#324): the same items in every theme.
            @if shell.menu.iter().any(|entry| entry.shown) {
                ul.side-main {
                    @for entry in shell.menu.iter().filter(|entry| entry.shown) {
                        @if entry.item == MenuItem::Status && shell.monitors_down > 0 {
                            (status_link(ui, entry, cut))
                        } @else {
                            (side_link(entry.href, &ui.t(menu_label(entry.item)), icon(menu_icon(entry.item)), menu_item_here(ui, entry), false, cut))
                        }
                    }
                }
            }
            @if !shell.items.is_empty() {
                // With the strip on, its items are drawn here too, for the
                // phone drawer only (`.drawer-only`: hidden from wide
                // screens, as the strip is from phones). With nothing else
                // here, the heading and the list are drawer-only as well.
                @let in_strip = |entry: &Entry| strip.is_some() && is_strip_kind(entry.kind);
                @let only_drawer = shell.items.iter().all(&in_strip);
                // Same order as the strip: what stays in the menu first, then
                // pages, then subdomains.
                @let drawn: Vec<&Entry> = match &strip {
                    Some(strip) => shell.items.iter().filter(|entry| !is_strip_kind(entry.kind)).chain(strip.iter().copied()).collect(),
                    None => shell.items.iter().collect(),
                };
                @if is_default(ui) {
                    p.side-group.drawer-only[only_drawer] #side-services { (ui.t(Text::NavServices)) }
                }
                ul.side-items.drawer-only[only_drawer] aria-labelledby=[is_default(ui).then_some("side-services")] {
                    @for entry in drawn.iter().copied() {
                        (side_link_in(&entry.href, &entry.label, named_icon(ui, entry.kind, &entry.label, &entry.icon), is_here(ui, &entry.href), entry.external, cut, in_strip(entry)))
                    }
                }
            }
            // Choosing what the menu holds is a setting, not a menu item
            // (2026-11-26): admins find it in Settings, members on Account.
            // Alerts moved to the bell by the account button (A1).
            ul.side-bottom {
                @if shell.who == Who::Admin {
                    (side_link(ADMIN_HOME, &ui.t(Text::NavSettings), icon("settings"), on_settings, false, cut))
                }
            }
        }
        a.drawer-backdrop href="#main" tabindex="-1" aria-hidden="true" {}
    }
}

/// Status while checks are down: its icon turns red and the number of
/// checks down sits beside it, so it does the old alert count's job.
fn status_link(ui: &Ui, entry: &MenuEntry, cut: bool) -> Markup {
    let label = ui.t(menu_label(entry.item));
    let down = ui.shell.monitors_down;
    html! {
        li {
            a.status-down href=(entry.href) title=(label) aria-current=[menu_item_here(ui, entry).then_some("page")] {
                (icon(menu_icon(entry.item)))
                span.label { (side_words(&label, cut)) }
                span.count.count-problem aria-hidden="true" { (down) }
                span.visually-hidden { ", " (ui.t(Text::NavStatusDown { count: down })) }
            }
        }
    }
}

/// How many pages and subdomains the top bar's strip shows as tabs; the rest
/// are under More. Decided on the server so it needs no script and can be
/// tested (the mockup overflowed at 8 at 1280 px).
pub const TOP_TABS: usize = 6;

/// Pages, then subdomains (sites, apps and links): what the strip holds.
/// Dashboards stay in the left menu, under Dashboards.
fn is_strip_kind(kind: Kind) -> bool {
    !matches!(kind, Kind::Dashboard)
}

fn is_page(kind: Kind) -> bool {
    matches!(kind, Kind::Page)
}

/// What the strip holds for this person: `None` when it is off, in another
/// theme, or they have nothing to put in it.
fn strip_items(ui: &Ui) -> Option<Vec<&Entry>> {
    let shell = &ui.shell;
    if !shell.signed_in() || !shell.top_tabs || !is_default(ui) {
        return None;
    }
    let mut items: Vec<&Entry> = shell
        .items
        .iter()
        .filter(|entry| is_strip_kind(entry.kind))
        .collect();
    if items.is_empty() {
        return None;
    }
    // Pages first, then subdomains, each in the order the sidebar gives.
    items.sort_by_key(|entry| !is_page(entry.kind));
    Some(items)
}

/// Whether the page draws the strip (the body gets `has-top-tabs`).
pub fn has_top_tabs(ui: &Ui) -> bool {
    strip_items(ui).is_some()
}

/// Whether the side menu holds nothing on a wide screen: no item of the
/// person's own, no Settings, and all the rest in the strip above. The phone
/// drawer still lists the strip's items.
pub fn side_menu_empty(ui: &Ui) -> bool {
    let shell = &ui.shell;
    shell.signed_in()
        && shell.who != Who::Admin
        && !shell.menu.iter().any(|entry| entry.shown)
        && (shell.items.is_empty()
            || (has_top_tabs(ui) && shell.items.iter().all(|entry| is_strip_kind(entry.kind))))
}

/// Splits the strip's items into the tabs and what goes under More. The
/// current item is always a tab: past the cap, it takes the last slot and the
/// item it displaces leads More.
fn split_tabs<'a>(items: &[&'a Entry], current: Option<usize>) -> (Vec<&'a Entry>, Vec<&'a Entry>) {
    if items.len() <= TOP_TABS {
        return (items.to_vec(), Vec::new());
    }
    let mut tabs: Vec<&Entry> = items[..TOP_TABS].to_vec();
    let mut more: Vec<&Entry> = items[TOP_TABS..].to_vec();
    if let Some(at) = current.filter(|at| *at >= TOP_TABS) {
        let displaced = tabs.pop();
        tabs.push(items[at]);
        more.retain(|entry| !std::ptr::eq(*entry, items[at]));
        if let Some(displaced) = displaced {
            more.insert(0, displaced);
        }
    }
    (tabs, more)
}

/// The strip of pages and subdomains under the top bar (Default theme, wide
/// screens). Works with no script: More is a `<details>`.
pub fn top_tabs(ui: &Ui) -> Markup {
    let Some(items) = strip_items(ui) else {
        return html! {};
    };
    let current = items.iter().position(|entry| is_here(ui, &entry.href));
    let (tabs, more) = split_tabs(&items, current);
    let tab = |entry: &Entry| {
        let here = is_here(ui, &entry.href);
        // Where it sits in the strip's order, and which group it is in under
        // More: the script that fits the strip puts items back by these.
        let at = items.iter().position(|other| std::ptr::eq(*other, entry));
        html! {
            li data-pos=[at] data-kind=(strip_kind(entry.kind)) {
                a.top-tab href=(entry.href) title=(entry.label) aria-current=[here.then_some("page")]
                    rel=[entry.external.then_some(NEW_TAB_REL)] {
                    @if ui.top_bar.has_mark() {
                        (strip_mark(ui, entry))
                    }
                    span.label { (entry.label) }
                }
            }
        }
    };
    let group = |heading: Text, of_pages: bool| {
        let list: Vec<&&Entry> = more
            .iter()
            .filter(|entry| is_page(entry.kind) == of_pages)
            .collect();
        html! {
            @if !list.is_empty() {
                p.more-group { (ui.t(heading)) }
                ul data-kind=(strip_kind(if of_pages { Kind::Page } else { Kind::App })) { @for entry in list { (tab(entry)) } }
            }
        }
    };
    html! {
        nav.top-tabs aria-label=(ui.t(Text::NavTopLabel)) data-style=(ui.top_bar.key())
            data-more=(ui.t(Text::NavTopMore)) data-pages=(ui.t(Text::NavTopPages)) data-subdomains=(ui.t(Text::NavTopSubdomains))
            data-more-icon=(format!("{SPRITE_PATH}#ellipsis")) {
            ul.tab-row {
                @for entry in tabs.iter() { (tab(entry)) }
                @if !more.is_empty() {
                    li.tab-more {
                        details.more {
                            summary.top-tab { (icon("ellipsis")) span.label { (ui.t(Text::NavTopMore)) } }
                            div.more-panel {
                                (group(Text::NavTopPages, true))
                                (group(Text::NavTopSubdomains, false))
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The group an item is in under More: pages, or subdomains (sites, apps and links).
fn strip_kind(kind: Kind) -> &'static str {
    if is_page(kind) { "pages" } else { "subdomains" }
}

/// A strip item's mark: its own picture, or when it has none its first
/// letter on a colour of its own (2026-12-18: pages and subdomains without
/// an icon used to look alike). High contrast keeps the plain picture.
fn strip_mark(ui: &Ui, entry: &Entry) -> Markup {
    let plain = matches!(&entry.icon, Icon::Ui(name) if name == entry.kind.default_icon());
    if plain
        && !ui.personal.high_contrast
        && let Some(first) = entry.label.chars().find(|c| c.is_alphanumeric())
    {
        let hue = crate::theme::app_colours::hue_for(&entry.label);
        return html! {
            span class=(format!("letter-icon tint-{}", hue.key)) aria-hidden="true" {
                (first.to_uppercase())
            }
        };
    }
    item_icon(&entry.icon)
}

/// Whether a menu item's page is the one shown. Dashboards covers each
/// dashboard.
fn menu_item_here(ui: &Ui, entry: &MenuEntry) -> bool {
    match entry.item {
        MenuItem::Dashboards => ["/dashboards", DASHBOARD]
            .iter()
            .any(|path| is_here(ui, path)),
        MenuItem::Status if entry.href == STATUS => is_here(ui, STATUS),
        // The Status page tab keeps its old address (0.0.5).
        MenuItem::Status => {
            is_in(ui, entry.href) || is_in(ui, crate::web::pages::common::ADMIN_UPTIME_STATUS)
        }
        // Activity is current on all of its tabs (Alerts is under the log's address).
        MenuItem::Activity => [ADMIN_ACTIVITY, ADMIN_VISITS, ADMIN_MAP]
            .iter()
            .any(|path| is_in(ui, path)),
        // Container pages keep their old addresses under Hosts and Settings;
        // whoever is on one is in Containers, not there.
        MenuItem::Containers => is_in(ui, entry.href) || in_containers(ui),
        MenuItem::Machines => is_in(ui, entry.href) && !in_containers(ui),
        _ => is_in(ui, entry.href),
    }
}

fn in_containers(ui: &Ui) -> bool {
    let path = ui.here.split('?').next().unwrap_or("");
    crate::web::pages::containers_section::part_of(path).is_some()
}

/// Whether the page is drawn in the Default theme, or a template on its layout. Only for how things look
/// (letter icons, group labels): never for which items are in the menu.
pub fn is_default(ui: &Ui) -> bool {
    crate::theme::builtin::default_layout(&ui.theme)
}

/// `/admin` or anything under it.
/// Admin pages that aren't settings (2026-11-25): the uptime monitor and
/// the network map, and (2026-12-18) Activity with its tabs: the log, the
/// visitor counts and the visitor map. They sit under `/admin` (main domain
/// only, open during maintenance) but without the settings menu, and the
/// menu's own links lead to them.
pub const OWN_ADMIN_PAGES: [&str; 6] = [
    ADMIN_MONITOR,
    ADMIN_NETWORK_MAP,
    ADMIN_ACTIVITY,
    ADMIN_VISITS,
    ADMIN_MAP,
    crate::web::pages::common::ADMIN_UPTIME_STATUS,
];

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
    // The other tabs of Apps.
    (
        crate::web::pages::common::ADMIN_CONNECTIONS,
        crate::web::pages::common::ADMIN_BOARD_APPS,
    ),
    (
        crate::web::pages::common::ADMIN_CONNECTIONS,
        crate::web::pages::common::ADMIN_INTEGRATIONS,
    ),
    // Groups is a tab of Users.
    (
        crate::web::pages::common::ADMIN_USERS,
        crate::web::pages::common::ADMIN_GROUPS,
    ),
    // Branding is a tab of Appearance.
    (
        crate::web::pages::common::ADMIN_LOOK,
        crate::web::pages::common::ADMIN_BRANDING,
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
                    @for (path, text, picture) in links.iter().filter(|(path, ..)| shown(&shell.features, &shell.ghostship, path)) {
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

/// A settings link's words: its plain name. The tokens link reads "Access
/// tokens" and shows "Access Tolkiens" while it's pointed at or reached with
/// Tab. That is a joke and is spelled that way on purpose (2026-12-14):
/// don't correct it or take it out. Screen readers always hear the plain
/// name, and both words hold the same space, so nothing moves.
pub fn link_words(ui: &Ui, text: Text) -> Markup {
    html! {
        @if text == Text::AdminTokensLink {
            span.swap {
                span.swap-real { (ui.t(text)) }
                span.swap-joke aria-hidden="true" { (ui.t(Text::AdminTokensLinkJoke)) }
            }
        } @else {
            (ui.t(text))
        }
    }
}

/// The number of unread Inbox messages after Inbox, and nothing when there
/// are none. The number is for the eye; screen readers hear "3 unread".
pub fn unread_badge(ui: &Ui, path: &str) -> Markup {
    let count = ui.shell.unread;
    let mine = ui.shell.reports_mine;
    html! {
        @if path == crate::web::pages::common::ADMIN_REPORTS && mine > 0 {
            span.count aria-hidden="true" { (mine) }
            span.visually-hidden { ", " (ui.t(Text::ReportsMineCount { count: mine })) }
        }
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

/// The cookie that keeps the Containers menu folded or open in this browser.
/// It holds `1` and nothing else; online its name starts with `__Host-` like
/// the light/dark cookie's.
pub fn section_cookie_name(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::HomeNetworkOnly => "bs_ctmenu",
        Exposure::Online => "__Host-bs_ctmenu",
    }
}

/// The `Set-Cookie` text for the Containers menu: folded is kept for a
/// year, open clears the cookie. Scripts can't read it.
pub fn section_cookie(exposure: Exposure, folded: bool) -> String {
    let name = section_cookie_name(exposure);
    let secure = match exposure {
        Exposure::HomeNetworkOnly => "",
        Exposure::Online => "; Secure",
    };
    if folded {
        format!("{name}=1; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax{secure}")
    } else {
        format!("{name}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax{secure}")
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

    #[test]
    fn the_bell_links_only_to_this_server() {
        // A page's own address keeps its query; an earlier bell= is replaced.
        assert_eq!(
            bell_link("/admin/monitor", "all"),
            "/admin/monitor?bell=all"
        );
        assert_eq!(
            bell_link("/containers?part=logs&bell=new&q=x", "7"),
            "/containers?part=logs&q=x&bell=7"
        );
        // An address anyone can write (a 404) never becomes a link elsewhere.
        for crafted in [
            "//evil.example/x",
            "//evil.example/x?bell=all",
            "/\\evil.example/x",
            "https://evil.example/",
            "",
        ] {
            assert_eq!(bell_link(crafted, "new"), "/?bell=new", "{crafted:?}");
        }
    }

    #[test]
    fn the_bell_views_read_back_as_written() {
        for view in [
            BellView::New(None),
            BellView::New(Some(12)),
            BellView::All(None),
            BellView::All(Some(12)),
        ] {
            assert_eq!(BellView::parse(&view.word()), Some(view));
        }
        assert_eq!(BellView::New(Some(9)).newest(), BellView::New(None));
        assert_eq!(BellView::All(None).older(5), BellView::All(Some(5)));
        assert_eq!(BellView::New(None).older(5).word(), "new-5");
        for bad in ["", "new-", "new-0", "new-x", "-3", "0", "all-4", "NEW"] {
            assert_eq!(BellView::parse(bad), None, "{bad:?}");
        }
    }

    fn context(who: Who) -> MenuContext {
        MenuContext {
            who,
            dashboards: false,
            features: crate::features::Features::default(),
            ghostship: GhostshipReach::ALL,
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

    fn reach(paired: bool, allowed: &[&str]) -> GhostshipReach {
        let machine = crate::machines::Machine {
            id: "machine-0001".into(),
            name: "box".into(),
            paired,
            hostname: String::new(),
            version: String::new(),
            os: String::new(),
            arch: String::new(),
            allowed: allowed.iter().map(|word| (*word).to_string()).collect(),
            made_at: 0,
            paired_at: None,
            last_seen: None,
            containers: Vec::new(),
            containers_at: None,
            containers_problem: None,
            containers_problem_facts: None,
            unlocked_until: None,
            watcher: false,
            reach: String::new(),
            features: Vec::new(),
        };
        GhostshipReach::from_machines(&[machine])
    }

    fn admin_with(ghostship: GhostshipReach) -> MenuContext {
        MenuContext {
            ghostship,
            features: crate::features::Features::ALL,
            ..context(Who::Admin)
        }
    }

    #[test]
    fn machines_item_waits_for_a_paired_machine() {
        // 2026-12-12: nothing greyed, nothing shown until a machine pairs.
        let none = admin_with(GhostshipReach::default());
        assert_eq!(menu_target(MenuItem::Machines, &none), None);
        // Added but never paired counts for nothing.
        let added = admin_with(reach(false, &["containers"]));
        assert_eq!(menu_target(MenuItem::Machines, &added), None);
        let paired = admin_with(reach(true, &["stats"]));
        assert_eq!(menu_target(MenuItem::Machines, &paired), Some(MACHINES));
        // Network waits for a paired machine as well (2026-12-18).
        assert_eq!(menu_target(MenuItem::Network, &none), None);
        assert_eq!(menu_target(MenuItem::Network, &added), None);
        assert_eq!(
            menu_target(MenuItem::Network, &paired),
            Some(ADMIN_NETWORK_MAP)
        );
        // Dashboards and Status are drawn without one.
        for item in [MenuItem::Dashboards, MenuItem::Status] {
            assert!(menu_target(item, &none).is_some(), "{item:?}");
        }
    }

    #[test]
    fn security_item_needs_switch_and_suricata() {
        let suricata = reach(true, &["suricata"]);
        assert_eq!(
            menu_target(MenuItem::Security, &admin_with(suricata)),
            Some(ADMIN_SECURITY)
        );
        assert_eq!(
            menu_target(MenuItem::Security, &admin_with(reach(true, &["stats"]))),
            None
        );
        let off = MenuContext {
            features: crate::features::Features::default(),
            ..admin_with(suricata)
        };
        assert_eq!(menu_target(MenuItem::Security, &off), None);
    }

    #[test]
    fn settings_machines_link_always_shown() {
        let features = crate::features::Features::ALL;
        assert!(shown(
            &features,
            &GhostshipReach::default(),
            crate::web::pages::common::ADMIN_MACHINES
        ));
        assert!(shown(
            &features,
            &reach(false, &[]),
            crate::web::pages::common::ADMIN_MACHINES
        ));
    }

    #[test]
    fn settings_containers_link_needs_containers() {
        let features = crate::features::Features::ALL;
        assert!(!shown(
            &features,
            &GhostshipReach::default(),
            crate::web::pages::common::ADMIN_CONTAINERS
        ));
        assert!(!shown(
            &features,
            &reach(true, &["stats"]),
            crate::web::pages::common::ADMIN_CONTAINERS
        ));
        assert!(shown(
            &features,
            &reach(true, &["containers"]),
            crate::web::pages::common::ADMIN_CONTAINERS
        ));
    }

    #[test]
    fn a_member_is_led_only_to_shared_dashboards() {
        // Whatever is on, a member's menu leads only to Dashboards,
        // once a board is shared (2026-11-28).
        let everything = MenuContext {
            dashboards: true,
            features: crate::features::Features::ALL,
            ..context(Who::Member)
        };
        for item in MenuItem::ALL {
            let target = menu_target(item, &everything);
            match item {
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
        // Activity needs no Ghostship (2026-12-18).
        assert_eq!(menu_target(MenuItem::Activity, &at), Some(ADMIN_ACTIVITY));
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
    fn activity_is_an_admin_item_with_or_without_ghostship() {
        // No machine paired: only Dashboards, Status and Activity are offered.
        let none = admin_with(GhostshipReach::default());
        let all = crate::sidebar::personal::arrange(&[], true);
        let offered: Vec<MenuItem> = menu_entries(&all, &none)
            .iter()
            .map(|entry| entry.item)
            .collect();
        assert_eq!(
            offered,
            [MenuItem::Dashboards, MenuItem::Status, MenuItem::Activity]
        );
        // Never a member's, shared board or not.
        let member = MenuContext {
            dashboards: true,
            ..context(Who::Member)
        };
        assert_eq!(menu_target(MenuItem::Activity, &member), None);
    }

    #[test]
    fn items_that_lead_nowhere_are_left_out_hidden_ones_kept() {
        let mut menu = crate::sidebar::personal::arrange(&[], false);
        menu[0].shown = false;
        let shared = MenuContext {
            dashboards: true,
            ..context(Who::Member)
        };
        let entries = menu_entries(&menu, &shared);
        let items: Vec<MenuItem> = entries.iter().map(|entry| entry.item).collect();
        assert_eq!(items, [MenuItem::Dashboards]);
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
