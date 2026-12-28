//! The building blocks every Bottleship screen is made from (f07).
//!
//! Each block brings its accessibility with it: a text field always has a
//! label tied to it, its hint and its problem are read out with it, a group
//! of choices always has a heading, and a notice says what kind it is in
//! words rather than by colour alone. Screens built from these blocks get
//! that for free.
//!
//! Blocks take a [`Text`], never plain words, so every screen stays
//! ready for translation (see [`crate::web::text`]).
//!
//! What visitors typed is escaped by maud before it reaches the page, so it
//! shows as text and never runs as code. Its "skip escaping" escape hatch is
//! blocked by the linter (see `clippy.toml`).

use std::borrow::Cow;
use std::sync::Arc;

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{Html, IntoResponse, Response};
use maud::{DOCTYPE, Markup, html};

use crate::web::text::{Language, Text};
use crate::web::theme::{CUSTOM_CSS_PATH, THEME_PATH};

/// Where Bottleship's one stylesheet is served from.
pub const STYLESHEET_PATH: &str = "/static/bottleship.css";

const STYLESHEET: &str = include_str!("../../static/bottleship.css");

/// For answers that may be private (a picture on a members' page): the
/// browser may keep a copy but must check first; shared caches must not.
pub const PRIVATE_NO_CACHE: &str = "private, no-cache";

/// For links that open another app in a new tab: the app can't reach back
/// into Bottleship's page, and isn't told which Bottleship page the click came from.
pub const NEW_TAB_REL: &str = "noopener noreferrer";

/// Bottleship's one script, for dashboards (see `static/dashboard.js`).
pub const DASHBOARD_SCRIPT_PATH: &str = "/static/dashboard.js";

const DASHBOARD_SCRIPT: &str = include_str!("../../static/dashboard.js");
/// Edit mode's script (step 48, 64b; see `static/board-edit.js`). Only
/// admins' pages in edit mode load it.
pub const BOARD_EDIT_SCRIPT_PATH: &str = "/static/board-edit.js";
const BOARD_EDIT_SCRIPT: &str = include_str!("../../static/board-edit.js");

/// One announcement banner, ready to show (step 22, f15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Banner {
    /// A warning, not just information. Said in words as well as drawn.
    pub warning: bool,
    /// Plain text, escaped like everything else on a page.
    pub message: String,
    /// When it ends, in the site's time zone.
    pub until: String,
}

/// What every block needs to know about the visitor and the site.
#[derive(Debug, Clone)]
pub struct Ui {
    pub language: Language,
    /// What this Bottleship is called (a setting). Shown at the top of every page,
    /// in the browser tab, and in people's authenticator apps.
    pub site_name: Arc<str>,
    /// Bottleship answers the home network only (f03: "clearly marked as local
    /// only"). Every page says so in its header.
    pub home_network_only: bool,
    /// Traefik is Bottleship's proxy, so words about Caddy say Traefik
    /// ([`crate::traefik::words::instead`]).
    pub traefik: bool,
    /// Traefik doesn't have the last change.
    pub traefik_behind: bool,
    /// The address of the page being answered (`/admin/users?x=1`), so a
    /// "sign in first" page can bring the visitor back here afterwards.
    pub here: Arc<str>,
    /// The page to come back to after a detour (setting up two-factor): the
    /// page itself, or for a sent form the page it was on. Empty when that
    /// isn't known.
    pub came_from: Arc<str>,
    /// The time zone dates are shown in (a setting; UTC until chosen).
    pub time_zone: jiff::tz::TimeZone,
    /// The admin's chosen theme.
    pub theme: Arc<str>,
    /// The theme has a light and a dark set, so each person's light/dark
    /// switch has something to switch between.
    pub theme_has_dark: bool,
    /// How the top bar's strip names its pages and subdomains.
    pub top_bar: crate::theme::top_bar::TopBar,
    /// Default's globe at the top of a dashboard.
    pub globe: crate::theme::globe::Globe,
    /// The motion in use is drawn by a script (#547).
    pub motion_script: bool,
    /// The live look's version, which the stylesheet's address carries.
    pub look_version: i64,
    /// Nobody is signed in, so the page is the sign-in screen or a public
    /// page: the only places the background picture shows.
    pub public_page: bool,
    /// This person's own accessibility switches.
    pub personal: crate::auth::PersonalLook,
    /// The live fun theme's colour set (step 26), when the theme has a
    /// scene: always one of its own keys. `None`: no scene.
    pub colour_set: Option<Arc<str>>,
    /// The live theme is a downloaded one with a scene (0.0.6): its colour
    /// sets, none when it has a light and a dark side instead.
    pub downloaded_sets: Option<Arc<[crate::theme::scene::ColourSet]>>,
    /// There are themes to download, so Appearance has a tab for them.
    pub theme_downloads: bool,
    /// A fingerprint of the admin's own CSS, when there is some.
    pub custom_css_version: Option<Arc<str>>,
    /// Switched-on plugins with CSS: key and version, each a stylesheet.
    pub plugin_css: Arc<[(Arc<str>, i64)]>,
    /// This browser switched the theme off (see [`THEME_OFF_PATH`]): the
    /// standard theme, and no custom CSS.
    pub plain_look: bool,
    /// The version of the admin's logo, when there is one: the address of
    /// the logo and the favicon carries it.
    pub logo_version: Option<i64>,
    /// The admin's one or two sentences about the site, for link previews.
    pub site_description: Arc<str>,
    /// The announcements this visitor sees, under the header.
    pub banners: Arc<[Banner]>,
    /// The whole site is in maintenance and this admin is let in anyway.
    pub in_maintenance: bool,
    /// The line under the name (Branding). Empty: none.
    pub tagline: Arc<str>,
    /// The version of the admin's square icon, when there is one.
    pub icon_version: Option<i64>,
    /// The frame around the page: who is looking, the sidebar items, their
    /// light/dark and fold choices (see [`crate::web::shell`]).
    pub shell: crate::web::shell::Shell,
    /// "What's new" notes this person hasn't seen yet (#491), newest
    /// first; empty on pages where the window never shows.
    pub whats_new: Arc<[&'static crate::whats_new::Notes]>,
    /// The person reading them is an admin or Co-Admin, so the "For
    /// admins" part is shown.
    pub whats_new_admin: bool,
}

/// Where the logo is served, and the browser's tab icon.
pub const LOGO_PATH: &str = "/site-logo";
pub const FAVICON_PATH: &str = "/favicon.ico";

tokio::task_local! {
    /// The [`Ui`] for the request being answered. The gate (see
    /// [`crate::web`]) sets it once per request from the settings, so every
    /// page, including refusals made deep inside axum, shows the same name.
    static CURRENT: Ui;
}

impl Ui {
    /// The words for `text` in this visitor's language.
    pub fn t(&self, text: Text) -> Cow<'static, str> {
        let said = text.say(self.language);
        if self.traefik {
            crate::traefik::words::instead(text, said)
        } else {
            said
        }
    }

    /// The words for `text` with `value` (a name, never more words) put
    /// where the text has `{}`, so a translation can put it elsewhere.
    pub fn t_with(&self, text: Text, value: &str) -> String {
        self.t(text).replacen("{}", value, 1)
    }

    /// The [`Ui`] for the request being answered. Outside a request (in a
    /// small test, say) it is the default: English, and the default name.
    pub fn current() -> Self {
        CURRENT.try_with(Ui::clone).unwrap_or_default()
    }

    /// The address of the look's stylesheet: Default on its own when this browser switched the look off, and
    /// otherwise the live look (the version makes browsers fetch a new copy
    /// after every change).
    pub fn theme_link(&self) -> String {
        if self.plain_look {
            format!("{THEME_PATH}?name={}", crate::theme::builtin::STANDARD)
        } else {
            format!("{THEME_PATH}?v={}", self.look_version)
        }
    }

    /// The classes on `<html>` for this person's own switches.
    pub fn html_classes(&self) -> String {
        [
            (self.personal.high_contrast, "a11y-contrast"),
            (self.personal.larger_text, "a11y-large"),
            (self.personal.less_motion, "a11y-calm"),
        ]
        .into_iter()
        .filter_map(|(on, class)| on.then_some(class))
        .collect::<Vec<_>>()
        .join(" ")
    }

    /// The custom CSS's fingerprint, unless this browser switched it off.
    pub fn shown_custom_css(&self) -> Option<&str> {
        (!self.plain_look)
            .then_some(self.custom_css_version.as_deref())
            .flatten()
    }

    /// The colour set to draw, unless this browser switched the theme off.
    pub fn scene_set(&self) -> Option<&str> {
        (!self.plain_look)
            .then_some(self.colour_set.as_deref())
            .flatten()
    }

    /// The live theme's colour sets, built in or downloaded.
    pub fn sets(&self) -> &[crate::theme::scene::ColourSet] {
        self.downloaded_sets
            .as_deref()
            .unwrap_or_else(|| crate::theme::scene::sets(&self.theme))
    }

    /// Whether the live theme draws a scene behind the page.
    pub fn has_scene(&self) -> bool {
        !self.plain_look
            && (self.downloaded_sets.is_some() || crate::theme::scene::scene(&self.theme).is_some())
    }

    /// The site whose settings the admin page being answered shows. `?site=`
    /// is only read on a site's own settings pages (see
    /// [`crate::web::site_scope::is_per_site`]); on every other page, and
    /// outside a request, it is the main site.
    pub fn chosen_site() -> crate::hub_site::HubSiteId {
        CURRENT
            .try_with(|ui| ui.shell.site)
            .unwrap_or(crate::hub_site::HubSiteId::MAIN)
    }

    /// Runs `work` (answering one request) with `self` as [`Ui::current`].
    pub async fn scope<F: Future>(self, work: F) -> F::Output {
        CURRENT.scope(self, work).await
    }
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            language: Language::default(),
            site_name: Arc::from(crate::auth::DEFAULT_SITE_NAME),
            home_network_only: false,
            traefik: false,
            traefik_behind: false,
            here: Arc::from("/"),
            came_from: Arc::from(""),
            time_zone: jiff::tz::TimeZone::UTC,
            theme: Arc::from(crate::theme::builtin::STANDARD),
            theme_has_dark: true,
            top_bar: crate::theme::top_bar::TopBar::default(),
            globe: crate::theme::globe::Globe::default(),
            motion_script: false,
            look_version: 1,
            public_page: false,
            personal: crate::auth::PersonalLook::default(),
            colour_set: None,
            downloaded_sets: None,
            theme_downloads: false,
            custom_css_version: None,
            plugin_css: Arc::from([]),
            plain_look: false,
            logo_version: None,
            site_description: Arc::from(""),
            banners: Arc::from([]),
            in_maintenance: false,
            tagline: Arc::from(crate::auth::DEFAULT_TAGLINE),
            icon_version: None,
            shell: crate::web::shell::Shell::default(),
            whats_new: Arc::from([]),
            whats_new_admin: false,
        }
    }
}

/// The `media` of a picture's dark side for someone who chose `mode`: the
/// device decides until a person picks light or dark. static/shell.js says the
/// same when the switch is pressed.
pub fn dark_side_media(mode: crate::auth::ViewMode) -> &'static str {
    match mode {
        crate::auth::ViewMode::Auto => "(prefers-color-scheme: dark)",
        crate::auth::ViewMode::Light => "not all",
        crate::auth::ViewMode::Dark => "all",
    }
}

/// Whether a page at `path` is drawn without custom or plugin CSS (#213):
/// Settings, sign-in, account, "Confirm it's you", set-up and invite pages.
pub fn own_styles_only(path: &str) -> bool {
    [
        "/admin", "/login", "/account", "/confirm", "/join", "/setup",
    ]
    .iter()
    .any(|prefix| {
        path.strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// A whole page: the frame around `main`, which holds what the page is about.
///
/// `has_problems` puts "Error:" at the start of the browser-tab title. The
/// title is the first thing a screen reader reads on a new page, so this is
/// how its user learns at once that something needs fixing.
pub fn page(ui: &Ui, title: Text, has_problems: bool, main: Markup) -> Response {
    page_titled(ui, &ui.t(title), has_problems, main)
}

/// [`page`], for a page whose title an admin wrote (a template page, say).
pub fn page_titled(ui: &Ui, title: &str, has_problems: bool, main: Markup) -> Response {
    page_with_meta(ui, title, has_problems, main, &Meta::default())
}

/// What a page tells search engines and link previews. Only pages open to
/// everyone carry any (see `crate::web::seo`).
#[derive(Debug, Clone, Default)]
pub struct Meta {
    /// `<meta name="description">` and `og:description`.
    pub description: Option<String>,
    /// Open Graph and Twitter card tags: set only for a page open to
    /// everyone.
    pub preview: Option<Preview>,
}

/// The link-preview tags for a public page. `url` and `image` are whole
/// addresses, and only set when Bottleship knows its own address.
#[derive(Debug, Clone)]
pub struct Preview {
    pub title: String,
    pub url: Option<String>,
    pub image: Option<String>,
}

/// [`page_titled`] with tags for search engines and link previews.
pub fn page_with_meta(
    ui: &Ui,
    title: &str,
    has_problems: bool,
    main: Markup,
    meta: &Meta,
) -> Response {
    let favicon = format!(
        "{}?v={}",
        FAVICON_PATH,
        ui.icon_version.or(ui.logo_version).unwrap_or(0)
    );
    let touch_icon = match ui.icon_version {
        Some(version) => format!("{FAVICON_PATH}?v={version}"),
        None => crate::web::assets::BRAND_TOUCH_ICON_PATH.to_string(),
    };
    let here_path = ui.here.split('?').next().unwrap_or("");
    // With more than one site, a site's own settings pages say which site
    // they are for, under the heading and in the browser tab.
    let for_site = ui
        .shell
        .current_site()
        .filter(|_| {
            ui.shell.several_sites()
                && ui.shell.who == crate::web::shell::Who::Admin
                && crate::web::site_scope::is_per_site(here_path)
        })
        .cloned();
    let title = match &for_site {
        Some(site) => format!(
            "{title} {} {}",
            ui.t(Text::ShellTaglineSeparator),
            site.name
        ),
        None => title.to_string(),
    };
    let main = match &for_site {
        Some(site) => {
            let line = html! {
                p.site-for {
                    (ui.t(Text::SiteForWord)) " " strong { (site.name) }
                    @if !site.domain.is_empty() { " \u{b7} " (site.domain) }
                }
            };
            after_heading(main, &line)
        }
        None => main,
    };
    let main = match &ui.shell.beside {
        Some(side) => crate::web::pages::containers_section::beside(side, main),
        None => main,
    };
    let full_title = browser_title(ui, &title, has_problems, here_path == "/");
    let mode = match ui.shell.mode {
        crate::auth::ViewMode::Auto => None,
        other => Some(other.word()),
    };
    let signed_in = ui.shell.signed_in();
    // Settings, sign-in, account and "Confirm it's you" pages are drawn with
    // Bottleship's own rules only: custom and plugin CSS could hide the
    // Co-Admin notices or dress one button up as another there (#213).
    let own_styles_only = own_styles_only(here_path);
    let admin_page = ui.shell.who == crate::web::shell::Who::Admin
        && crate::web::shell::is_in(ui, crate::web::pages::common::ADMIN_HOME)
        && !crate::web::shell::own_admin_page(ui);
    // A stack's pages and the container forms sit under `/admin` without
    // being settings: they are Containers'.
    let container_page = crate::web::pages::containers_section::part_of(here_path).is_some();
    let settings_area = admin_page && !container_page;
    // Email and Cloudflare are drawn compact in one column of short groups and folds,
    // not two columns of sections (bottleship.css, "Every Settings page, compact").
    let one_column = settings_area
        && [
            crate::web::pages::common::ADMIN_MAIL,
            crate::web::pages::common::ADMIN_CLOUDFLARE,
            crate::web::pages::common::ADMIN_CLOUDFLARE_ONLINE,
        ]
        .contains(&here_path);
    // A board gets the room: the menu beside it is icons only.
    let on_a_board = here_path == crate::web::pages::common::DASHBOARD;
    // Default's globe lies behind the top of
    // every page with the menu, and of a dashboard seen signed out
    // (2026-12-19). static/globe.js draws it from these words.
    let globe =
        (&*ui.theme == crate::theme::globe::THEME && !ui.plain_look && (signed_in || on_a_board))
            .then(|| ui.globe.for_page())
            .flatten();
    // `tabindex="-1"` lets the skip link move focus here.
    let content = html! {
        main #main tabindex="-1" {
            (main)
        }
    };
    let markup = html! {
        (DOCTYPE)
        html lang=(ui.language.code()) dir=(ui.language.direction().as_attribute()) class=[Some(ui.html_classes()).filter(|classes| !classes.is_empty())] data-mode=[mode] data-set=[ui.scene_set()] {
            head {
                meta charset="utf-8";
                // Never stops people zooming in.
                meta name="viewport" content="width=device-width, initial-scale=1";
                // Dark Reader (a browser extension) repaints every colour: QR codes
                // no camera reads, no painting in Gothic, pale words on white.
                // Bottleship has dark looks of its own, so it says no, the way
                // Dark Reader offers sites.
                meta name="darkreader-lock";
                title { (full_title) }
                // The theme's colours, Bottleship's own rules, then the admin's
                // CSS last so it can change anything.
                link rel="stylesheet" href=(ui.theme_link());
                link rel="stylesheet" href=(STYLESHEET_PATH);
                @if ui.personal.less_motion {
                    link rel="stylesheet" href=(crate::web::assets::CALM_STYLE_PATH);
                }
                // Each plugin's own stylesheet, then the admin's.
                @if !ui.plain_look && !own_styles_only {
                    @for (key, version) in ui.plugin_css.iter() {
                        link rel="stylesheet" href=(format!("{}/{}.css?v={}", crate::web::theme::PLUGIN_CSS_PATH, key, version));
                    }
                }
                @if let Some(version) = ui.shown_custom_css().filter(|_| !own_styles_only) {
                    link rel="stylesheet" href=(format!("{}?v={}", CUSTOM_CSS_PATH, version));
                }
                link rel="icon" href=(favicon);
                link rel="apple-touch-icon" href=(touch_icon);
                // Not deferred: it must be listening before the first frame.
                @if ui.motion_script {
                    script src=(crate::web::assets::MOTION_SCRIPT_PATH) {}
                }
                @if !ui.personal.less_motion {
                    script src=(crate::web::assets::ARRIVE_SCRIPT_PATH) {}
                }
                script src=(crate::web::assets::SHELL_SCRIPT_PATH) defer {}
                // Futurism's line work: the shapes first, then the script that
                // draws them (deferred scripts run in this order). Only a
                // downloaded Futurism can be the live theme.
                @if !ui.plain_look && &*ui.theme == "futurism" {
                    script src=(crate::web::assets::FUTURISM_LIB_SCRIPT_PATH) defer {}
                    script src=(crate::web::assets::FUTURISM_SCRIPT_PATH) defer {}
                }
                @if globe.is_some() {
                    @for script in crate::web::assets::GLOBE_SCRIPTS {
                        script src=(script) defer {}
                    }
                }
                @if let Some(description) = &meta.description {
                    meta name="description" content=(description);
                }
                @if let Some(preview) = &meta.preview {
                    meta property="og:title" content=(preview.title);
                    meta property="og:site_name" content=(ui.site_name);
                    meta property="og:type" content="website";
                    @if let Some(description) = &meta.description {
                        meta property="og:description" content=(description);
                    }
                    @if let Some(url) = &preview.url {
                        meta property="og:url" content=(url);
                    }
                    @if let Some(image) = &preview.image {
                        meta property="og:image" content=(image);
                    }
                    meta name="twitter:card" content="summary";
                }
            }
            body.public[ui.public_page && !ui.plain_look].with-sidebar[signed_in].has-top-tabs[crate::web::shell::has_top_tabs(ui)].is-folded[signed_in && (ui.shell.folded || on_a_board)].in-settings[settings_area].one-column[one_column].on-board[on_a_board].side-empty[crate::web::shell::side_menu_empty(ui)] data-globe=[globe.as_deref()] data-select-all=[signed_in.then(|| ui.t(Text::BellSelectAll))] {
                // The first thing a keyboard reaches, so nobody has to tab
                // through the header on every page.
                // A fun theme's scene (step 26): empty layers its CSS draws on.
                @if ui.has_scene() {
                    (scene_layer(ui))
                }
                a.skip-link href="#main" { (ui.t(Text::SkipToContent)) }
                (crate::web::shell::top_bar(ui))
                (crate::web::shell::top_tabs(ui))
                (crate::web::shell::sidebar(ui))
                // The banners sit inside the page body, so the fixed sidebar
                // never covers them.
                div.page-body {
                    // What's new after an update (#491): a box at the top
                    // without scripts, a dialog with them (shell.js).
                    (crate::web::pages::whats_new::window(ui))
                    @for banner in ui.banners.iter() {
                        div.banner.banner-warning[banner.warning] role="status" {
                            strong.banner-label {
                                (ui.t(if banner.warning { Text::BannerWarning } else { Text::BannerInformation }))
                            }
                            " "
                            (banner.message)
                            " "
                            span.banner-until { (ui.t_with(Text::BannerUntil, &banner.until)) }
                        }
                    }
                    @if ui.traefik_behind && here_path != crate::web::pages::common::ADMIN_CADDY {
                        div.banner.banner-warning role="status" {
                            strong.banner-label { (ui.t(Text::BannerWarning)) }
                            " "
                            (crate::traefik::words::BEHIND)
                            " "
                            a href=(crate::web::pages::common::ADMIN_CADDY) { (crate::traefik::words::BEHIND_LINK) }
                        }
                    }
                    @if ui.in_maintenance {
                        div.banner.banner-warning role="status" {
                            strong.banner-label { (ui.t(Text::BannerWarning)) }
                            " "
                            (ui.t(Text::MaintenanceAdminNotice))
                        }
                    }
                    @if settings_area {
                        // shell.js asks before a change elsewhere on the page
                        // is lost (design critique 2026-11-28, finding 6).
                        div.settings-layout data-unsaved=(ui.t(Text::SettingsUnsavedAsk)) {
                            (crate::web::shell::settings_menu(ui))
                            (content)
                        }
                    } @else if admin_page {
                        // Still asks before what was typed there is lost.
                        div data-unsaved=(ui.t(Text::SettingsUnsavedAsk)) { (content) }
                    } @else {
                        (content)
                    }
                    (footer(ui))
                }
            }
        }
    };
    let html = crate::web::site_scope::carry_in_page(&markup.into_string(), ui.shell.site);
    Html(html).into_response()
}

/// The line under every page: a link to the privacy notice, so it is never
/// more than one click away (privacy decision 6).
pub fn footer(ui: &Ui) -> Markup {
    html! {
        footer.site-footer {
            nav aria-label=(ui.t(Text::FooterLabel)) {
                a href=(crate::web::pages::common::PRIVACY) { (ui.t(Text::FooterPrivacy)) }
            }
        }
    }
}

/// A page with no menu or top bar around it: the sign-in box over a page
/// whose HTML asks for it (#461). Only the theme and Bottleship's own
/// rules (no custom or plugin CSS, as on the sign-in page, #213).
pub fn bare_page(ui: &Ui, title: &str, body_class: &str, body: Markup) -> Response {
    let favicon = format!(
        "{}?v={}",
        FAVICON_PATH,
        ui.icon_version.or(ui.logo_version).unwrap_or(0)
    );
    let mode = match ui.shell.mode {
        crate::auth::ViewMode::Auto => None,
        other => Some(other.word()),
    };
    let markup = html! {
        (DOCTYPE)
        html lang=(ui.language.code()) dir=(ui.language.direction().as_attribute()) class=[Some(ui.html_classes()).filter(|classes| !classes.is_empty())] data-mode=[mode] {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="darkreader-lock";
                title { (browser_title(ui, title, false, ui.here.split('?').next() == Some("/"))) }
                link rel="stylesheet" href=(ui.theme_link());
                link rel="stylesheet" href=(STYLESHEET_PATH);
                @if ui.personal.less_motion {
                    link rel="stylesheet" href=(crate::web::assets::CALM_STYLE_PATH);
                }
                link rel="icon" href=(favicon);
                @if ui.motion_script {
                    script src=(crate::web::assets::MOTION_SCRIPT_PATH) {}
                }
                @if !ui.personal.less_motion {
                    script src=(crate::web::assets::ARRIVE_SCRIPT_PATH) {}
                }
                script src=(crate::web::assets::SHELL_SCRIPT_PATH) defer {}
                // Futurism's line work: the shapes first, then the script that
                // draws them (deferred scripts run in this order). Only a
                // downloaded Futurism can be the live theme.
                @if !ui.plain_look && &*ui.theme == "futurism" {
                    script src=(crate::web::assets::FUTURISM_LIB_SCRIPT_PATH) defer {}
                    script src=(crate::web::assets::FUTURISM_SCRIPT_PATH) defer {}
                }
            }
            body class=(body_class) {
                (body)
            }
        }
    };
    let html = crate::web::site_scope::carry_in_page(&markup.into_string(), ui.shell.site);
    Html(html).into_response()
}

/// `line` put right after the first heading of `main`. Both are finished
/// maud output, already escaped, so nothing a visitor typed is added here
/// unescaped; this joins two escaped pieces and nothing else.
#[allow(clippy::disallowed_types)]
fn after_heading(main: Markup, line: &Markup) -> Markup {
    let joined = main
        .into_string()
        .replacen("</h1>", &format!("</h1>{}", line.0), 1);
    maud::PreEscaped(joined)
}

/// What the browser calls a page with tabs: the tab, then the page
/// ("Images · Containers"), so two tabs open side by side can be told apart.
pub fn tab_title(ui: &Ui, tab: &str, page: &str) -> String {
    [tab, &*ui.t(Text::SiteDotSeparator), page].concat()
}

/// The browser-tab title: `Page – Name`, and on Home `Name – Tagline`. A page
/// with problems starts with "Error:".
fn browser_title(ui: &Ui, title: &str, has_problems: bool, is_home: bool) -> String {
    let dash = ui.t(Text::ShellTaglineSeparator);
    let mut full = String::new();
    if has_problems {
        full.push_str(&ui.t(Text::TitleErrorPrefix));
        full.push(' ');
    }
    if is_home {
        full.push_str(&ui.site_name);
        if !ui.tagline.is_empty() {
            full.push_str(&format!(" {dash} {}", ui.tagline));
        }
    } else {
        full.push_str(&format!("{title} {dash} {}", ui.site_name));
    }
    full
}

/// What a [`TextField`] is for. It sets the box's type and the keyboard and
/// spelling help the browser offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// Ordinary words.
    Text,
    /// A name that must be typed exactly: no capital letter forced on the
    /// first letter, no spell-check underline.
    Username,
    /// A code typed exactly as given (a sign-in code or recovery code): no
    /// forced capital letter, no spell-check underline.
    Code,
    /// Shown as dots, and never autocorrected.
    Password,
    /// A [`InputKind::Password`] box for a password or key that is already
    /// saved. The saved one is never sent back to the browser, so the empty
    /// box shows [`SAVED_SECRET_SHOWN`] instead of looking as if nothing is
    /// saved. Leaving it empty keeps the saved one.
    SavedPassword,
    /// A code made of digits. Phones show the number keypad.
    Digits,
    /// A date and time, picked in the browser's own date box (or typed as
    /// `2026-11-20 18:00` where the browser has none).
    DateTime,
}

/// What an empty box for a saved password or key shows (2026-12-06:
/// stars, not a blank space). Only a stand-in: the
/// box's value stays empty, so it is never sent as the password.
pub const SAVED_SECRET_SHOWN: &str = "*************";

impl InputKind {
    /// [`InputKind::SavedPassword`] when one is saved, else
    /// [`InputKind::Password`].
    pub fn secret(saved: bool) -> Self {
        if saved {
            Self::SavedPassword
        } else {
            Self::Password
        }
    }
}

/// A one-line text box.
pub struct TextField<'a> {
    /// The form name, also used as the box's `id`. Letters and `_` only.
    pub name: &'static str,
    pub label: Text,
    pub hint: Option<Text>,
    /// What is in the box now (what the visitor typed last time, if any).
    pub value: &'a str,
    pub problem: Option<Text>,
    /// Tells browsers and password managers what goes here, for example
    /// `"username"`, `"email"`, or `"off"`.
    pub autocomplete: &'static str,
    pub input: InputKind,
}

pub fn text_field(ui: &Ui, field: &TextField<'_>) -> Markup {
    text_field_hinted(ui, field, field.hint.map(|hint| ui.t(hint).into_owned()))
}

/// A [`text_field`] whose hint is words already put together (with a value
/// in them, such as Bottleship's domain). `field.hint` is not used.
pub fn text_field_hinted(ui: &Ui, field: &TextField<'_>, hint: Option<String>) -> Markup {
    text_field_as(ui, field, hint, field.name)
}

/// A [`text_field_hinted`] whose `id` is not its form name: for a box that
/// comes again further down the page, once per row of a list. Two boxes with
/// one `id` leave the second with no name for a screen reader.
pub fn text_field_as(ui: &Ui, field: &TextField<'_>, hint: Option<String>, id: &str) -> Markup {
    let hint_id = format!("{id}-hint");
    let problem_id = format!("{id}-problem");
    // Read out after the label: the hint, then the problem.
    let described_by: Vec<&str> = [
        hint.as_ref().map(|_| hint_id.as_str()),
        field.problem.map(|_| problem_id.as_str()),
    ]
    .into_iter()
    .flatten()
    .collect();
    let described_by = (!described_by.is_empty()).then(|| described_by.join(" "));

    html! {
        div.field.field-has-problem[field.problem.is_some()] {
            label.label for=(id) { (ui.t(field.label)) }
            @if let Some(hint) = &hint {
                p.hint id=(hint_id) { (hint) }
            }
            @if let Some(problem) = field.problem {
                (field_problem(ui, Some(&problem_id), problem))
            }
            input.text-input
                type=(match field.input {
                    InputKind::Password | InputKind::SavedPassword => "password",
                    InputKind::DateTime => "datetime-local",
                    _ => "text",
                })
                id=(id)
                name=(field.name)
                value=(field.value)
                placeholder=[(field.input == InputKind::SavedPassword).then_some(SAVED_SECRET_SHOWN)]
                autocomplete=(field.autocomplete)
                inputmode=[(field.input == InputKind::Digits).then_some("numeric")]
                autocapitalize=[(field.input != InputKind::Text).then_some("off")]
                spellcheck=[(field.input != InputKind::Text).then_some("false")]
                aria-describedby=[described_by]
                aria-invalid=[field.problem.map(|_| "true")];
        }
    }
}

/// A box for choosing a file to upload. The form around it must send
/// `enctype="multipart/form-data"`.
pub struct FileField {
    /// The form name, also used as the box's `id`. Letters and `_` only.
    pub name: &'static str,
    pub label: Text,
    pub hint: Option<Text>,
    pub problem: Option<Text>,
    /// The kinds of file the picker offers first, such as `".zip,.html"`.
    /// Only a convenience: the server checks what actually arrives.
    pub accept: &'static str,
}

/// A file picker, labelled and described like a [`text_field`].
pub fn file_field(ui: &Ui, field: &FileField) -> Markup {
    let hint_id = format!("{}-hint", field.name);
    let problem_id = format!("{}-problem", field.name);
    let described_by: Vec<&str> = [
        field.hint.map(|_| hint_id.as_str()),
        field.problem.map(|_| problem_id.as_str()),
    ]
    .into_iter()
    .flatten()
    .collect();
    let described_by = (!described_by.is_empty()).then(|| described_by.join(" "));

    html! {
        div.field.field-has-problem[field.problem.is_some()] {
            label.label for=(field.name) { (ui.t(field.label)) }
            @if let Some(hint) = field.hint {
                p.hint id=(hint_id) { (ui.t(hint)) }
            }
            @if let Some(problem) = field.problem {
                (field_problem(ui, Some(&problem_id), problem))
            }
            input.file-input
                type="file"
                id=(field.name)
                name=(field.name)
                accept=(field.accept)
                autocomplete="off"
                aria-describedby=[described_by]
                aria-invalid=[field.problem.map(|_| "true")];
        }
    }
}

/// One option in a [`choices`] group.
#[derive(Debug, Clone, Copy)]
pub struct Choice {
    /// What the form sends. Letters and `_` only.
    pub value: &'static str,
    pub label: Text,
}

/// A group of options where exactly one is picked.
///
/// The group is a `fieldset` with a `legend`, so a screen reader reads the
/// question ("Colours") along with each answer ("Dark").
pub fn choices(
    ui: &Ui,
    name: &'static str,
    legend: Text,
    options: &[Choice],
    picked: &str,
) -> Markup {
    html! {
        fieldset.field {
            legend.label { (ui.t(legend)) }
            div.choices {
                @for option in options {
                    @let id = format!("{name}-{}", option.value);
                    div.choice {
                        input type="radio" id=(id) name=(name) value=(option.value)
                            checked[option.value == picked];
                        label for=(id) { (ui.t(option.label)) }
                    }
                }
            }
        }
    }
}

/// [`choices`] with a hint under some options, tied to its radio by
/// `aria-describedby` (#201: what each Cloudflare mode means, beside it).
pub fn choices_hinted(
    ui: &Ui,
    name: &'static str,
    legend: Text,
    options: &[(Choice, Option<Text>)],
    picked: &str,
) -> Markup {
    html! {
        fieldset.field {
            legend.label { (ui.t(legend)) }
            div.choices {
                @for (option, hint) in options {
                    @let id = format!("{name}-{}", option.value);
                    @let hint_id = format!("{id}-hint");
                    div.choice {
                        input type="radio" id=(id) name=(name) value=(option.value)
                            aria-describedby=[hint.map(|_| hint_id.as_str())]
                            checked[option.value == picked];
                        div {
                            label for=(id) { (ui.t(option.label)) }
                            @if let Some(hint) = hint {
                                p.hint #(hint_id) { (ui.t(*hint)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One box in a [`checkboxes`] list. Unlike [`Choice`], the value and
/// label come from data (a group's number and name), not from Bottleship's words.
pub struct Checkbox {
    pub value: String,
    pub label: String,
    pub checked: bool,
}

/// A list where any number of boxes may be ticked, such as the groups a
/// person is in. Like [`choices`], it is a `fieldset` with a `legend`, so the
/// question is read with each answer. `empty` is shown when there are no
/// boxes at all, so the question never stands alone with nothing under it.
pub fn checkboxes(
    ui: &Ui,
    name: &'static str,
    legend: Text,
    boxes: &[Checkbox],
    empty: Text,
) -> Markup {
    html! {
        fieldset.field {
            legend.label { (ui.t(legend)) }
            @if boxes.is_empty() {
                p.hint { (ui.t(empty)) }
            }
            div.choices {
                @for (index, item) in boxes.iter().enumerate() {
                    @let id = format!("{name}-{index}");
                    div.choice {
                        input type="checkbox" id=(id) name=(name) value=(item.value)
                            checked[item.checked];
                        label for=(id) { (item.label) }
                    }
                }
            }
        }
    }
}

/// One checkbox on its own (not in a [`checkboxes`] list), such as "Let new
/// people join". It is a `.field`, so it gets the same room as any other
/// field and its hint never sits on top of the button under it; the hint
/// goes with the label, beside the box, linked by `aria-describedby` (design
/// review 2026-11-23, #201).
pub struct CheckboxField {
    /// What the form sends (`1` when ticked); also the box's `id`.
    pub name: &'static str,
    pub label: Text,
    pub hint: Option<Text>,
    pub checked: bool,
}

pub fn checkbox_field(ui: &Ui, field: &CheckboxField) -> Markup {
    let hint_id = format!("{}-hint", field.name);
    html! {
        div.field {
            div.choice {
                input type="checkbox" id=(field.name) name=(field.name) value="1"
                    aria-describedby=[field.hint.map(|_| hint_id.as_str())]
                    checked[field.checked];
                div {
                    label for=(field.name) { (ui.t(field.label)) }
                    @if let Some(hint) = field.hint {
                        p.hint #(hint_id) { (ui.t(hint)) }
                    }
                }
            }
        }
    }
}

/// [`checkboxes`] in named groups (#201): one `fieldset` for the whole
/// choice, and one inside it for each group, so a long list reads as a few
/// short ones. Empty groups are left out. Box ids run on across groups,
/// after `id_prefix`, which must differ between forms on one page (review
/// of #227: Notifications has a form per place).
pub fn grouped_checkboxes(
    ui: &Ui,
    id_prefix: &str,
    name: &'static str,
    legend: Text,
    groups: &[(String, Vec<Checkbox>)],
    empty: Text,
) -> Markup {
    let mut index = 0usize;
    html! {
        fieldset.field.grouped-choices {
            legend.label { (ui.t(legend)) }
            @if groups.iter().all(|(_, boxes)| boxes.is_empty()) {
                p.hint { (ui.t(empty)) }
            }
            div.choice-groups {
                @for (heading, boxes) in groups.iter().filter(|(_, boxes)| !boxes.is_empty()) {
                    fieldset.choice-group {
                        legend { (heading) }
                        div.choices {
                            @for item in boxes {
                                @let id = { index += 1; format!("{id_prefix}-{index}") };
                                div.choice {
                                    input type="checkbox" id=(id) name=(name) value=(item.value)
                                        checked[item.checked];
                                    label for=(id) { (item.label) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// [`grouped_checkboxes`], each group folded under its name and how many of
/// its boxes are ticked (kept right while ticking by `shell.js`).
pub fn folded_checkboxes(
    ui: &Ui,
    id_prefix: &str,
    name: &'static str,
    legend: Text,
    groups: &[(String, Vec<Checkbox>)],
) -> Markup {
    let mut index = 0usize;
    html! {
        fieldset.field.grouped-choices {
            legend.label { (ui.t(legend)) }
            div.folded-groups {
                @for (heading, boxes) in groups.iter().filter(|(_, boxes)| !boxes.is_empty()) {
                    details.folded-group {
                        summary {
                            span { (heading) }
                            (' ')
                            span.folded-count {
                                span data-ticked { (boxes.iter().filter(|item| item.checked).count()) }
                                (' ') (ui.t(Text::CountOf)) (' ') (boxes.len())
                            }
                        }
                        div.choices {
                            @for item in boxes {
                                @let id = { index += 1; format!("{id_prefix}-{index}") };
                                div.choice {
                                    input type="checkbox" id=(id) name=(name) value=(item.value)
                                        checked[item.checked];
                                    label for=(id) { (item.label) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A drop-down list of names, grouped by the part before the first `/`
/// (`America/New_York` goes under "America"), so a keyboard user can jump
/// by typing a name's first letters. Names without a `/` come first.
pub struct GroupedSelect<'a> {
    pub name: &'static str,
    pub label: Text,
    pub hint: Text,
    /// In the order they should appear.
    pub options: &'a [String],
    pub chosen: &'a str,
    pub problem: Option<Text>,
}

pub fn grouped_select(ui: &Ui, field: &GroupedSelect<'_>) -> Markup {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut lone = Vec::new();
    for name in field.options {
        match name.split_once('/') {
            None => lone.push(name.as_str()),
            Some((group, _)) => match groups.last_mut() {
                Some((last, list)) if *last == group => list.push(name),
                _ => groups.push((group, vec![name])),
            },
        }
    }
    let hint_id = format!("{}-hint", field.name);
    let problem_id = format!("{}-problem", field.name);
    let described_by = match field.problem {
        Some(_) => format!("{hint_id} {problem_id}"),
        None => hint_id.clone(),
    };
    html! {
        div.field.field-has-problem[field.problem.is_some()] {
            label.label for=(field.name) { (ui.t(field.label)) }
            p.hint id=(hint_id) { (ui.t(field.hint)) }
            @if let Some(problem) = field.problem {
                (field_problem(ui, Some(&problem_id), problem))
            }
            select.text-input.grouped-select id=(field.name) name=(field.name)
                aria-describedby=(described_by)
                aria-invalid=[field.problem.map(|_| "true")] {
                @for name in &lone {
                    option value=(name) selected[*name == field.chosen] { (name) }
                }
                @for (group, list) in &groups {
                    optgroup label=(group) {
                        @for name in list {
                            option value=(name) selected[*name == field.chosen] { (name) }
                        }
                    }
                }
            }
        }
    }
}

/// The select of [`grouped_select`] alone (the settings rows draw the label
/// and hint themselves; `aria-describedby` points at the row's hint).
pub fn grouped_select_bare(name: &str, options: &[String], chosen: &str) -> Markup {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut lone = Vec::new();
    for option in options {
        match option.split_once('/') {
            None => lone.push(option.as_str()),
            Some((group, _)) => match groups.last_mut() {
                Some((last, list)) if *last == group => list.push(option),
                _ => groups.push((group, vec![option])),
            },
        }
    }
    let hint_id = format!("{name}-hint");
    html! {
        select.text-input.grouped-select id=(name) name=(name) aria-describedby=(hint_id) {
            @for zone in &lone {
                option value=(zone) selected[*zone == chosen] { (zone) }
            }
            @for (group, list) in &groups {
                optgroup label=(group) {
                    @for zone in list {
                        option value=(zone) selected[*zone == chosen] { (zone) }
                    }
                }
            }
        }
    }
}

/// One thing to fix, linked to the field it is about.
#[derive(Debug, Clone, Copy)]
pub struct Problem {
    /// The `name` of the field (which is also its `id`).
    pub field: &'static str,
    pub text: Text,
}

/// The list of things to fix, shown at the top of a form.
///
/// Each item links to its field, so keyboard and screen reader users can jump
/// straight to it. Shows nothing when there are no problems.
pub fn problem_list(ui: &Ui, problems: &[Problem]) -> Markup {
    html! {
        @if !problems.is_empty() {
            div.problem-list role="group" aria-labelledby="problem-list-heading" {
                h2 #problem-list-heading { (ui.t(Text::ProblemsHeading)) }
                ul {
                    @for problem in problems {
                        li { a href=(format!("#{}", problem.field)) { (ui.t(problem.text)) } }
                    }
                }
            }
        }
    }
}

/// What kind of notice this is. The kind is always said in words, never by
/// colour alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Important,
    Done,
}

pub fn notice(ui: &Ui, kind: NoticeKind, text: Text) -> Markup {
    let (class, label) = match kind {
        NoticeKind::Important => ("notice notice-important", Text::NoticeImportant),
        NoticeKind::Done => ("notice notice-done", Text::NoticeDone),
    };
    html! {
        p class=(class) {
            strong.notice-label { (ui.t(label)) }
            " "
            (ui.t(text))
        }
    }
}

/// A [`notice`] with more under its words, in the same box.
pub fn notice_and(ui: &Ui, kind: NoticeKind, text: Text, more: Markup) -> Markup {
    let (class, label) = match kind {
        NoticeKind::Important => ("notice notice-important", Text::NoticeImportant),
        NoticeKind::Done => ("notice notice-done", Text::NoticeDone),
    };
    html! {
        div class=(class) {
            p {
                strong.notice-label { (ui.t(label)) }
                " "
                (ui.t(text))
            }
            (more)
        }
    }
}

/// A [`notice`] with a name or an address put into its words (where the text
/// has `{}`).
pub fn notice_with(ui: &Ui, kind: NoticeKind, text: Text, value: &str) -> Markup {
    let (class, label) = match kind {
        NoticeKind::Important => ("notice notice-important", Text::NoticeImportant),
        NoticeKind::Done => ("notice notice-done", Text::NoticeDone),
    };
    html! {
        p class=(class) {
            strong.notice-label { (ui.t(label)) }
            " "
            (ui.t_with(text, value))
        }
    }
}

/// A form for adding something, folded under its own button words ("Add
/// check") so a page of lists isn't a wall of open forms (design review
/// 2026-11-21). `open`: show it unfolded, as when the list is still empty
/// or a link filled it in. No script needed.
pub fn add_form(ui: &Ui, summary: Text, open: bool, form: Markup) -> Markup {
    html! {
        details.add-form open[open] {
            summary { (ui.t(summary)) }
            (form)
        }
    }
}

/// What a page head holds besides its title ([`page_head`]). All parts are
/// optional, so `PageHead::default()` is a page with only its h1.
#[derive(Default)]
pub struct PageHead<'a> {
    /// The h1's `id`, for a page whose `main` is labelled by it.
    pub id: Option<&'a str>,
    /// What the page is for, in one or two sentences.
    pub lead: Option<Markup>,
    /// The rest of what used to be the intro, folded under "How this works".
    pub more: Option<Markup>,
    /// A related page: its link words and address ("See also: Look").
    pub see_also: Option<(Text, &'a str)>,
}

impl<'a> PageHead<'a> {
    /// A head with its lead: `PageHead::lead(..).more(..).see_also(..)`.
    pub fn lead(lead: impl maud::Render) -> Self {
        Self {
            lead: Some(lead.render()),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn more(self, more: impl maud::Render) -> Self {
        Self {
            more: Some(more.render()),
            ..self
        }
    }

    #[must_use]
    pub fn see_also(self, words: Text, href: &'a str) -> Self {
        Self {
            see_also: Some((words, href)),
            ..self
        }
    }

    #[must_use]
    pub fn id(self, id: &'a str) -> Self {
        Self {
            id: Some(id),
            ..self
        }
    }
}

/// The top of every settings page (design review 2026-11-23, #201): the h1,
/// then the lead (what the page is for, one or two sentences), then the
/// longer explanation folded under "How this works", then a "See also" link.
/// Before this, the line under each h1 meant something different on each
/// page: a purpose, a cross-reference, or a bare link.
pub fn page_head(ui: &Ui, title: &str, head: PageHead<'_>) -> Markup {
    let how = head.id.unwrap_or("page");
    html! {
        header.page-head {
            @if let Some(more) = head.more {
                h1 { (explained(ui, head.id, how, title, more)) }
            } @else {
                h1 id=[head.id] { (title) }
            }
            @if let Some(lead) = head.lead {
                p.lead { (lead) }
            }
            @if let Some((words, href)) = head.see_also {
                p.see-also { (ui.t(Text::SeeAlso)) " " a href=(href) { (ui.t(words)) } }
            }
        }
    }
}

/// What goes inside a heading with a longer explanation (#467, #606): the
/// words, an "i" button and the text it opens. A native popover, so it works
/// by click, tap and keyboard, closes with Esc and needs no script
/// (`static/shell.js` only places it beside the button). `id` names the words
/// alone, not the button.
fn explained(ui: &Ui, id: Option<&str>, key: &str, title: &str, more: Markup) -> Markup {
    let how = [key, "-how"].concat();
    let name = ui.t(Text::HowThisWorks);
    html! {
        span.how-title id=[id] { (title) }
        button.how-button type="button" popovertarget=(how) aria-label=(name) title=(name) { "i" }
        span.how-text id=(how) popover { (more) }
    }
}

/// An h2 whose longer explanation opens from an "i" beside it.
pub fn h2_explained(ui: &Ui, id: &str, title: &str, more: Markup) -> Markup {
    html! {
        h2 { (explained(ui, Some(id), id, title, more)) }
    }
}

/// [`section_titled`] with [`h2_explained`] as its heading.
pub fn section_explained(
    ui: &Ui,
    id: &str,
    heading: &str,
    more: Markup,
    hint: Option<Markup>,
    body: Markup,
) -> Markup {
    html! {
        section.card.part aria-labelledby=(id) {
            (h2_explained(ui, id, heading, more))
            @if let Some(hint) = hint {
                p.hint { (hint) }
            }
            (body)
        }
    }
}

/// One part of a settings page (design review 2026-11-23, #201): a card
/// holding its h2, an optional hint, then what is set now and the form(s)
/// that change it. Before this, pages built parts differently: cards without
/// h2s, h2s outside their cards, status lines floating between them.
pub fn section(ui: &Ui, id: &str, heading: Text, hint: Option<Markup>, body: Markup) -> Markup {
    section_titled(id, &ui.t(heading), hint, body)
}

/// [`section`] with a heading that isn't one fixed text (a name, a count).
pub fn section_titled(id: &str, heading: &str, hint: Option<Markup>, body: Markup) -> Markup {
    html! {
        section.card.part aria-labelledby=(id) {
            h2 #(id) { (heading) }
            @if let Some(hint) = hint {
                p.hint { (hint) }
            }
            (body)
        }
    }
}

/// "Only an admin signed in with two-factor can change this" (design review
/// 2026-11-21): one box with its own link inside, so the way out sits with
/// the warning, and one per page.
pub fn two_factor_gate(ui: &Ui, text: Text) -> Markup {
    html! {
        div.notice.notice-important {
            p {
                strong.notice-label { (ui.t(Text::NoticeImportant)) }
                " "
                (ui.t(text))
            }
            p { a href=(crate::web::pages::common::set_up_two_factor(&ui.came_from)) { (ui.t(Text::SetUpTwoFactorLink)) } }
        }
    }
}

/// A text whose `[bracketed]` words link to `href`, so prose that names
/// another settings page links it instead of spelling out "Settings, X"
/// (design review 2026-11-23, #201). Only the first pair counts; a text
/// with no brackets comes out as it is.
pub fn linked(ui: &Ui, text: Text, href: &str) -> Markup {
    let words = ui.t(text);
    let split = words.split_once('[').and_then(|(before, rest)| {
        rest.split_once(']')
            .map(|(label, after)| (before, label, after))
    });
    html! {
        @if let Some((before, label, after)) = split {
            (before) a href=(href) { (label) } (after)
        } @else {
            (words)
        }
    }
}

/// An empty list (DESIGN.md, Components: what this is, why it's empty, how
/// to add the first one). `what` is the short line ("No tokens yet."), `how`
/// says where to make it, its `[bracketed]` words linking to `start` (the
/// form's heading, or another page) when there is one. One box, so an empty
/// page reads as "start here", not as a bare sentence (design review
/// 2026-11-23, #201).
pub fn empty_state(ui: &Ui, what: Text, how: Text, start: Option<&str>) -> Markup {
    let how = html! {
        @if let Some(start) = start {
            (linked(ui, how, start))
        } @else {
            (ui.t(how))
        }
    };
    empty_box(ui, what, how)
}

/// The same box, where how to add the first one is more than one sentence
/// with one link.
pub fn empty_box(ui: &Ui, what: Text, how: Markup) -> Markup {
    html! {
        div.empty-state {
            p { strong { (ui.t(what)) } }
            p { (how) }
        }
    }
}

/// The way to the import that fills an empty page (2026-12-17: every
/// import is on the Import page, and on its own page until there is data).
/// What an import page didn't read or leaves out: the same block on every
/// import page, last inside the card with the list (design review,
/// 2026-12-17; the approved Caddyfile picture puts it there).
pub fn not_read(id: &str, heading: &str, intro: Option<&str>, items: Markup) -> Markup {
    html! {
        div.import-not-read role="group" aria-labelledby=(id) {
            h3 #(id) { (heading) }
            @if let Some(intro) = intro { p { (intro) } }
            ul { (items) }
        }
    }
}

pub fn import_link(label: &str, href: &str) -> Markup {
    html! { p.import-link { a href=(href) { (label) } } }
}

/// A page's forms for an admin who may change them (`can_change`, a sign-in
/// that used two-factor); otherwise the same forms inside a disabled
/// `fieldset`, so what is set still shows but nothing can be typed in only to
/// be refused on sending (design review 2026-11-23, #201). Goes after
/// [`two_factor_gate`]. Locked, the group says so in its legend and every
/// control in it is drawn as switched off, so nothing looks usable that isn't
/// (design review 2, #234).
pub fn gated(ui: &Ui, can_change: bool, forms: Markup) -> Markup {
    html! {
        @if can_change {
            (forms)
        } @else {
            fieldset.gated disabled {
                legend.locked { (crate::web::shell::icon("lock")) " " (ui.t(Text::LockedLegend)) }
                (forms)
            }
        }
    }
}

/// Under a fact shown read-only because changing it needs two-factor: says
/// so where the form would be, not only in the box at the top (#234).
pub fn locked_tag(ui: &Ui) -> Markup {
    html! {
        p.locked-tag { (crate::web::shell::icon("lock")) " " (ui.t(Text::LockedTag)) }
    }
}

/// Tabs across the top of a page that has more than one part (Pages,
/// Users). Each tab is its own address, so they are plain links in a named
/// `nav`, with `aria-current="page"` on the one shown; no script is needed.
/// `current` is the address of the tab being shown.
pub fn tabs(ui: &Ui, label: Text, all: &[(&str, Text)], current: &str) -> Markup {
    html! {
        nav.tabs aria-label=(ui.t(label)) {
            ul {
                @for (path, text) in all {
                    li {
                        a href=(path) aria-current=[(*path == current).then_some("page")] {
                            (ui.t(*text))
                        }
                    }
                }
            }
        }
    }
}

/// A QR code for `contents`, drawn as an SVG picture inside the page.
///
/// Inside the page, not a separate image file: the picture holds a secret
/// (the two-factor key), and a file at its own address could be cached or
/// fetched again. It needs no script and no inline style, so it fits Bottleship's
/// browser rules (see [`crate::web`]).
///
/// It is always black on white, in dark mode too: some phone cameras can't
/// read a light-on-dark code. Screen readers hear `label`; the page must also
/// offer the same contents as text, since not everyone can scan.
///
/// Gives nothing if the contents are too long for a QR code.
pub fn qr_code(ui: &Ui, contents: &str, label: Text) -> Option<Markup> {
    use qrcodegen::{QrCode, QrCodeEcc};

    // "Medium" error correction still scans with a smudge or glare on the
    // screen, and keeps the code small enough to scan from a phone held close.
    let code = QrCode::encode_text(contents, QrCodeEcc::Medium).ok()?;
    // The standard asks for a blank border four squares wide.
    const BORDER: i32 = 4;
    let size = code.size();
    let mut squares = String::new();
    for y in 0..size {
        for x in 0..size {
            if code.get_module(x, y) {
                squares.push_str(&format!("M{},{}h1v1h-1z", x + BORDER, y + BORDER));
            }
        }
    }
    let view = size + BORDER * 2;
    Some(html! {
        svg.qr-code
            xmlns="http://www.w3.org/2000/svg"
            viewBox=(format!("0 0 {view} {view}"))
            role="img"
            aria-label=(ui.t(label))
            shape-rendering="crispEdges" {
            // Closed explicitly, so the picture is also valid on its own as XML.
            rect width=(view) height=(view) fill="#ffffff" {}
            path d=(squares) fill="#000000" {}
        }
    })
}

/// The button that sends a form.
pub fn submit_button(ui: &Ui, text: Text) -> Markup {
    html! {
        button.button type="submit" { (ui.t(text)) }
    }
}

/// A media server with its own button colours and font (#479).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brand {
    Jellyfin,
    Plex,
}

impl Brand {
    /// Its class in `static/bottleship.css`, where its colours and font live.
    pub fn class(self) -> &'static str {
        match self {
            Self::Jellyfin => "btn-jellyfin",
            Self::Plex => "btn-plex",
        }
    }
}

/// [`submit_button`] in a media server's own colour and font (#479;
/// 2026-12-06: one in Jellyfin's purple, one in Plex's yellow-orange, each in
/// its app's font). The words always name the server, so the colour
/// never carries the meaning; high contrast makes it a plain button.
pub fn brand_button(ui: &Ui, brand: Brand, text: Text) -> Markup {
    html! {
        button class={ "button " (brand.class()) } type="submit" { (ui.t(text)) }
    }
}

/// A button for something that undoes or leaves (sign out, turn off), so it
/// doesn't look like the main thing to do on the page. It is still a full-size
/// button with its words on it; only the colours differ.
///
/// `context` is extra words read out only by screen readers, so that a page
/// with several "Sign out" buttons tells them apart: a phrase and the value
/// that sets this button apart ("the browser last used", "2026-11-11 18:04").
pub fn secondary_button(ui: &Ui, text: Text, context: Option<(Text, &str)>) -> Markup {
    html! {
        button.button.button-secondary type="submit" {
            (ui.t(text))
            @if let Some((phrase, value)) = context {
                (screen_reader_context(ui, phrase, value))
            }
        }
    }
}

/// Where people can give money to the team. Without an address there is no
/// button.
pub const DONATE_ADDRESS: Option<&str> = None;

/// The version box's button to give money to the team (2026-12-22), in a new
/// tab.
pub fn donate_button(ui: &Ui, address: Option<&str>) -> Markup {
    html! {
        @if let Some(address) = address {
            a.button.button-secondary.donate href=(address) target="_blank" rel=(NEW_TAB_REL) {
                (crate::web::shell::icon("heart"))
                (ui.t(Text::DonateButton))
                (screen_reader_context(ui, Text::OpensInNewTab, ""))
            }
        }
    }
}

/// A button for something that can't be undone: its own look (see
/// `.button-danger`), so it is not mistaken for the ordinary buttons.
pub fn danger_button(ui: &Ui, text: Text) -> Markup {
    html! {
        button.button.button-danger type="submit" { (ui.t(text)) }
    }
}

/// The problem shown under a field, starting with "Error:" for screen
/// readers (sighted people see the red border instead).
pub fn field_problem(ui: &Ui, id: Option<&str>, problem: Text) -> Markup {
    html! {
        p.field-problem id=[id] {
            span.visually-hidden { (ui.t(Text::FieldErrorPrefix)) " " }
            (ui.t(problem))
        }
    }
}

/// Words read only by screen readers after a link or button's own words, so
/// that a page with several "Delete" links says which each one is for: a
/// phrase and the value that sets it apart ("the group", "Family").
pub fn screen_reader_context(ui: &Ui, phrase: Text, value: &str) -> Markup {
    html! {
        span.visually-hidden { " " (ui.t(phrase)) " " (value) }
    }
}

/// Words for a box in a table row, read by screen readers only: what the
/// box is and whose row it is in ("Rank for Robin").
pub fn row_box_name(ui: &Ui, what: Text, whose: &str) -> Markup {
    html! {
        (ui.t(what)) " " (ui.t(Text::ForName)) " " (whose)
    }
}

/// The empty layers a fun theme's scene draws on (step 26): hidden from
/// screen readers, never focusable, and nothing in them but the scene's CSS.
/// `data-moon` is tonight's phase, for a scene that draws the real moon;
/// `data-unicorn` the words for the button shell.js puts over Rainbow
/// Vomit's unicorn (#478).
pub fn scene_layer(ui: &Ui) -> Markup {
    html! {
        div.scene aria-hidden="true" data-moon=(crate::theme::moon::frame(crate::web::now())) data-unicorn=(ui.t(Text::UnicornButton)) {
            @for layer in 1..=crate::theme::scene::LAYERS {
                i class=(format!("scene-{layer}")) {}
            }
        }
    }
}

/// Two pieces of text with a space between (pages keep their own words and
/// spaces out of their code, see `tests/screens.rs`).
pub fn spaced(first: &str, second: &str) -> String {
    format!("{first} {second}")
}

/// Names written one after another with commas.
pub fn comma_list(items: &[&str]) -> String {
    items.join(", ")
}

/// A label and its value on one line, such as "Before: Family".
/// An app's or server's own error text on an admin page (#467): one
/// sentence on what to check for the common cases (a certificate, a
/// refused or unreachable address, no answer in time), then the text
/// itself under "What the server answered:".
pub fn server_answer(ui: &Ui, answer: &str) -> Markup {
    let lower = answer.to_lowercase();
    let check = if ["certificate", "tls", "ssl", "handshake"]
        .iter()
        .any(|word| lower.contains(word))
    {
        Some(Text::ServerAnswerTls)
    } else if lower.contains("refused") {
        Some(Text::ServerAnswerRefused)
    } else if ["timed out", "timeout", "deadline"]
        .iter()
        .any(|word| lower.contains(word))
    {
        Some(Text::ServerAnswerTimedOut)
    } else if [
        "unreachable",
        "no route",
        "dns",
        "resolve",
        "not known",
        "lookup",
    ]
    .iter()
    .any(|word| lower.contains(word))
    {
        Some(Text::ServerAnswerUnreachable)
    } else {
        None
    };
    html! {
        @if let Some(check) = check {
            p { (ui.t(check)) }
        }
        p.hint { (ui.t(Text::ServerAnsweredLabel)) " " code { (answer) } }
    }
}

pub fn labelled_value(ui: &Ui, label: Text, value: &str) -> Markup {
    html! {
        span.change { (ui.t(label)) " " (value) }
    }
}

/// A value the form carries along without showing it, such as which sign-in
/// a code belongs to. Never put anything private here that the page's reader
/// shouldn't see: it is in the page's source.
/// The boxes that describe the invite-time list (its hint and its warning),
/// for `aria-describedby`.
pub const INVITE_DAYS_DESCRIBED: &str = "days-hint days-warning";

pub fn hidden_field(name: &'static str, value: &str) -> Markup {
    html! {
        input type="hidden" name=(name) value=(value);
    }
}

/// Serves the stylesheet.
///
/// `no-cache` makes browsers fetch it again on each page, so an upgrade never
/// leaves an old look behind. It is small enough that this costs little.
/// Serves the dashboard script.
pub async fn dashboard_script() -> Response {
    (
        [
            (CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (CACHE_CONTROL, "no-cache"),
        ],
        DASHBOARD_SCRIPT,
    )
        .into_response()
}

/// Serves edit mode's script.
pub async fn board_edit_script() -> Response {
    (
        [
            (CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (CACHE_CONTROL, "no-cache"),
        ],
        BOARD_EDIT_SCRIPT,
    )
        .into_response()
}

pub async fn stylesheet() -> Response {
    (
        [
            (CONTENT_TYPE, "text/css; charset=utf-8"),
            (CACHE_CONTROL, "no-cache"),
        ],
        STYLESHEET,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    const ADDRESS: &str = "otpauth://totp/Bottleship:sam?secret=JBSWY3DPEHPK3PXP&issuer=Bottleship&algorithm=SHA1&digits=6&period=30";

    /// `--<name>: #rrggbb` from the central stylesheet.
    fn token(css: &str, name: &str) -> String {
        let at = css.find(&format!("--{name}: ")).expect(name) + name.len() + 4;
        css[at..at + 7].to_owned()
    }

    /// A click while a page comes in reaches the page, not the browser's
    /// picture of it. For every motion, a downloaded theme's too: a theme names
    /// one of Bottleship's and has no such rule of its own.
    #[test]
    fn clicks_go_through_a_page_to_page_animation() {
        let css = include_str!("../../static/bottleship.css");
        assert!(css.contains("\n::view-transition { pointer-events: none; }\n"));
    }

    /// #479: Jellyfin's and Plex's buttons read in every state, keep the
    /// theme's focus rings, and step aside for high contrast.
    #[test]
    fn brand_buttons_read_in_every_state() {
        let css = include_str!("../../static/bottleship.css");
        for brand in ["jellyfin", "plex"] {
            let words = token(css, &format!("brand-{brand}-text"));
            for state in ["", "-hover", "-pressed"] {
                let fill = token(css, &format!("brand-{brand}{state}"));
                let ratio = crate::theme::contrast::contrast(&fill, &words).unwrap();
                assert!(
                    ratio >= 4.5,
                    "{brand}{state}: {fill} with {words} is {ratio:.2}"
                );
            }
        }
        assert_eq!(token(css, "brand-plex"), "#e5a00d");
        // The focus rings are the theme's own two colours (one of them is
        // always 3:1 on the page, see theme::contrast).
        let focus = css.find("btn-plex):focus-visible").unwrap();
        assert!(css[focus..focus + 300].contains("var(--focus-outline)"));
        assert!(css[focus..focus + 300].contains("var(--focus)"));
        // Only outside high contrast.
        let start = css
            .find("button.button:is(.btn-jellyfin, .btn-plex) {")
            .unwrap();
        let guard = css[..start]
            .rfind("@media not ((prefers-contrast: more) or (forced-colors: active))")
            .unwrap();
        assert!(start - guard < 200);
        assert!(css[start - 120..start].contains(":root:not(.a11y-contrast)"));
        for file in ["notosans-semibold.woff2", "opensans-semibold.woff2"] {
            let bytes = crate::theme::fonts::bundled(file).unwrap();
            assert!(
                bytes.starts_with(crate::theme::fonts::WOFF2_MAGIC) && bytes.len() < 64 * 1024,
                "{file}"
            );
        }
    }

    #[test]
    fn a_brand_button_is_a_submit_button_with_the_brands_class() {
        let ui = Ui::default();
        let html = brand_button(&ui, Brand::Plex, Text::PlexSignInButton).into_string();
        assert!(
            html.starts_with("<button class=\"button btn-plex\" type=\"submit\">"),
            "{html}"
        );
        let html = brand_button(&ui, Brand::Jellyfin, Text::JellyfinImportButton).into_string();
        assert!(html.contains("button btn-jellyfin"));
    }

    #[test]
    fn settings_and_sign_in_pages_get_no_custom_css() {
        // #213
        for own in [
            "/admin",
            "/admin/look",
            "/login",
            "/login/code",
            "/account",
            "/confirm/passkey/start",
            "/join",
            "/join/abc",
            "/setup",
            "/setup/restore",
        ] {
            assert!(own_styles_only(own), "{own}");
        }
        for themed in [
            "/",
            "/administrators",
            "/blog/admin",
            "/loginx",
            "/apps",
            "/joined",
            "/setups",
        ] {
            assert!(!own_styles_only(themed), "{themed}");
        }
    }

    #[test]
    fn a_saved_secret_shows_stars_but_never_sends_them() {
        let ui = Ui::default();
        let field = |saved| {
            text_field(
                &ui,
                &TextField {
                    name: "api_key",
                    label: Text::JellyfinKeyLabel,
                    hint: None,
                    value: "",
                    problem: None,
                    autocomplete: "off",
                    input: InputKind::secret(saved),
                },
            )
            .into_string()
        };
        let saved = field(true);
        assert!(saved.contains(r#"type="password""#), "{saved}");
        assert!(saved.contains(r#"placeholder="*************""#), "{saved}");
        // The stars are only shown: the value sent stays empty.
        assert!(saved.contains(r#"value="""#), "{saved}");
        let unsaved = field(false);
        assert!(unsaved.contains(r#"type="password""#), "{unsaved}");
        assert!(!unsaved.contains("placeholder"), "{unsaved}");
    }

    #[test]
    fn bracketed_words_become_the_link_and_the_rest_stays_text() {
        let ui = Ui::default();
        let html = linked(&ui, Text::IntegrationsPluginHint, "/admin/plugins").into_string();
        assert!(
            html.contains(r#"under <a href="/admin/plugins">Plugins</a>."#),
            "{html}"
        );
        assert!(!html.contains('['), "{html}");
        // No brackets: the words as they are.
        let plain = linked(&ui, Text::PluginsNone, "/x").into_string();
        assert_eq!(plain, "No plugins are installed.");
    }

    #[test]
    fn an_empty_state_links_its_start_only_when_given_one() {
        let ui = Ui::default();
        let linked_box = empty_state(
            &ui,
            Text::RedirectsNone,
            Text::RedirectsNoneHow,
            Some("#redirect-add"),
        )
        .into_string();
        assert!(
            linked_box.contains(r##"<a href="#redirect-add">Add a redirect</a>"##),
            "{linked_box}"
        );
        let plain =
            empty_state(&ui, Text::RedirectsNone, Text::RedirectsNoneHow, None).into_string();
        assert!(!plain.contains("<a "), "{plain}");
    }

    #[test]
    fn a_lone_checkbox_is_a_field_with_its_hint_beside_the_box() {
        let ui = Ui::default();
        let html = checkbox_field(
            &ui,
            &CheckboxField {
                name: "own_certificate",
                label: Text::ConnectionOwnCertificateLabel,
                hint: Some(Text::ConnectionOwnCertificateHint),
                checked: true,
            },
        )
        .into_string();
        // One field, so it gets a field's room before the button under it.
        assert!(html.starts_with(r#"<div class="field">"#), "{html}");
        assert!(
            html.contains(r#"aria-describedby="own_certificate-hint""#),
            "{html}"
        );
        assert!(html.contains(r#"id="own_certificate-hint""#), "{html}");
        assert!(html.contains(" checked"), "{html}");
        // The hint sits with the label, beside the box, not under the form.
        assert!(html.ends_with("</p></div></div></div>"), "{html}");

        let bare = checkbox_field(
            &ui,
            &CheckboxField {
                name: "new_people",
                label: Text::ProviderNewPeopleLabel,
                hint: None,
                checked: false,
            },
        )
        .into_string();
        assert!(!bare.contains("aria-describedby"), "{bare}");
        assert!(!bare.contains(" checked"), "{bare}");
    }

    #[test]
    fn a_page_head_keeps_lead_more_and_see_also_apart() {
        let ui = Ui::default();
        let full = page_head(
            &ui,
            "Look",
            PageHead {
                id: Some("look-heading"),
                lead: Some(html! { "Colours and type." }),
                more: Some(html! { "Themes come from packages." }),
                see_also: Some((Text::BrandingTitle, "/admin/branding")),
            },
        )
        .into_string();
        assert!(
            full.starts_with(
                r#"<header class="page-head"><h1><span class="how-title" id="look-heading">Look</span><button "#
            ),
            "{full}"
        );
        assert!(
            full.contains(r#"<p class="lead">Colours and type.</p>"#),
            "{full}"
        );
        assert!(
            full.contains(r#"popovertarget="look-heading-how" aria-label="How this works""#),
            "{full}"
        );
        assert!(
            full.contains(
                r#"<span class="how-text" id="look-heading-how" popover>Themes come from packages.</span></h1>"#
            ),
            "{full}"
        );
        assert!(
            full.contains(r#"<p class="see-also">See also: <a href="/admin/branding">"#),
            "{full}"
        );
        // In that order: the heading and its "i", purpose, cross-reference.
        let (how, lead, see) = (
            full.find("how-text").unwrap(),
            full.find("class=\"lead\"").unwrap(),
            full.find("see-also").unwrap(),
        );
        assert!(how < lead && lead < see, "{full}");

        let bare = page_head(&ui, "Users", PageHead::default()).into_string();
        assert_eq!(bare, r#"<header class="page-head"><h1>Users</h1></header>"#);
    }

    #[test]
    fn a_section_is_one_card_named_by_its_heading() {
        let ui = Ui::default();
        let html = section(
            &ui,
            "logo-heading",
            Text::LogoHeading,
            Some(html! { "A picture." }),
            html! { form {} },
        )
        .into_string();
        assert!(
            html.starts_with(r#"<section class="card part" aria-labelledby="logo-heading"><h2 id="logo-heading">"#),
            "{html}"
        );
        assert!(
            html.contains(r#"<p class="hint">A picture.</p><form>"#),
            "{html}"
        );
        assert!(html.ends_with("</form></section>"), "{html}");
    }

    #[test]
    fn a_locked_group_says_so_in_its_legend() {
        // Design review 2 (#234): a locked form looked live.
        let ui = Ui::default();
        let open = gated(&ui, true, html! { form {} }).into_string();
        assert_eq!(open, "<form></form>");
        let locked = gated(&ui, false, html! { form {} }).into_string();
        assert!(
            locked.starts_with(r#"<fieldset class="gated" disabled><legend class="locked">"#),
            "{locked}"
        );
        assert!(
            locked.contains("changing them needs a sign-in with two-factor"),
            "{locked}"
        );
        assert!(locked.ends_with("<form></form></fieldset>"), "{locked}");
        let tag = locked_tag(&ui).into_string();
        assert!(tag.starts_with(r#"<p class="locked-tag">"#), "{tag}");
    }

    #[test]
    fn a_qr_code_is_a_labelled_picture_in_the_page() {
        let ui = Ui::default();
        let svg = qr_code(&ui, ADDRESS, Text::SetUpQrLabel)
            .unwrap()
            .into_string();
        assert!(svg.starts_with("<svg class=\"qr-code\""));
        assert!(svg.contains(" role=\"img\""));
        let label = ui.t(Text::SetUpQrLabel);
        assert!(svg.contains(&format!(" aria-label=\"{label}\"")));
        // Black on white whatever the page's colours, and no style attribute
        // (Bottleship's browser rules refuse inline styles).
        assert!(svg.contains("fill=\"#ffffff\""));
        assert!(svg.contains("fill=\"#000000\""));
        assert!(!svg.contains("style="));
        // The secret is drawn, never written into the picture as text.
        assert!(!svg.contains("JBSWY3DPEHPK3PXP"));
    }

    /// Dark Reader made the two-factor QR code unreadable and broke the
    /// themes' backgrounds (found in 0.0.3).
    #[tokio::test]
    async fn every_page_asks_dark_reader_to_leave_it_alone() {
        let ui = Ui::default();
        for response in [
            page(&ui, Text::SetUpStep1Heading, false, html! {}),
            bare_page(&ui, "Sign in", "", html! {}),
        ] {
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                .await
                .unwrap();
            let body = String::from_utf8(bytes.to_vec()).unwrap();
            let head = body.split("</head>").next().unwrap();
            assert!(head.contains("<meta name=\"darkreader-lock\">"), "{head}");
        }
    }

    #[test]
    fn the_same_contents_always_draw_the_same_code() {
        let ui = Ui::default();
        let once = qr_code(&ui, ADDRESS, Text::SetUpQrLabel).unwrap();
        let again = qr_code(&ui, ADDRESS, Text::SetUpQrLabel).unwrap();
        assert_eq!(once.into_string(), again.into_string());
    }

    #[test]
    fn the_donate_button_opens_its_address_and_is_left_out_without_one() {
        let ui = Ui::default();
        let shown = donate_button(&ui, Some("https://give.example/team")).into_string();
        assert!(
            shown.contains("href=\"https://give.example/team\""),
            "{shown}"
        );
        assert!(
            shown.contains("rel=\"noopener noreferrer\"") && shown.contains("target=\"_blank\""),
            "{shown}"
        );
        assert!(shown.contains("Donate to bottleship team"), "{shown}");
        assert!(donate_button(&ui, None).into_string().is_empty());
    }

    #[test]
    fn contents_too_long_for_a_qr_code_give_nothing() {
        let far_too_long = "A".repeat(10_000);
        assert!(qr_code(&Ui::default(), &far_too_long, Text::SetUpQrLabel).is_none());
    }
}
