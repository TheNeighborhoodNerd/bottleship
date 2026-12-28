//! `/`: Home (the homepage plan, 2026-11-17, replacing "there is no homepage").
//!
//! `/` shows what Settings -> Homepage says for the person asking (see
//! [`crate::home`]): the sign-in screen, Bottleship Home, the admin's own Home,
//! a page, a dashboard, or it sends them on to an app or a website. When a
//! choice can't be used (it was deleted, isn't open to this person, or has no
//! file) they get Bottleship Home, or the sign-in screen if they aren't signed
//! in; admins see a warning on the Homepage screen.
//!
//! Everything here goes through the one access check, so Home never shows or
//! opens anything the sidebar wouldn't.
//!
//! Bottleship Home is a landing page for people: the site's name, a welcome
//! and what they may open. It shows no status or management information to
//! anyone, admins included (2026-11-26: Home is a landing page for
//! people, not a place with management information for admins; the
//! dashboard is for that). Until an admin writes a welcome, an example one says
//! what the site is for, how to get an account and who to ask.

use axum::response::Response;

use crate::access::{Viewer, may_see};
use crate::apps::AppId;
use crate::auth::AuthError;
use crate::content::{PageId, PageInfo};
use crate::dashboards::DashboardId;
use crate::home::{Audience, Choice, TileGroup};
use crate::sidebar::{Icon, Kind, Sidebar, assemble};
use crate::sites::SiteId;
use crate::web::pages::common::{
    ADMIN_DASHBOARDS, ADMIN_HOME, ADMIN_LANDING, SETUP, SIGN_IN, redirect, server_error,
    sign_in_then,
};
use crate::web::pages::dashboards::dashboard_url;
use crate::web::pages::home_services;
use crate::web::shell::{Reach, candidates, is_default, named_icon, site_link};
use crate::web::text::Text;
use crate::web::ui::Ui;
use crate::web::{AppState, Context};
use maud::{Markup, html};

/// What a choice comes to for one person.
pub enum Resolved {
    SignIn,
    Builtin,
    Page(Box<PageInfo>),
    /// Send them to this address (a dashboard, an app or a website).
    Go(String),
    /// The choice can't be used by this person.
    Unusable,
}

/// How this request reached Bottleship, for working out where apps and
/// websites are opened.
pub async fn reach_of(context: &Context) -> Result<Reach, AuthError> {
    let online = matches!(
        context.state.auth.exposure().await?,
        crate::auth::Exposure::Online
    );
    Ok(Reach {
        online,
        host: context.host.clone(),
        at_home: context.at_home,
    })
}

/// Works out what `choice` comes to for `viewer`. The same function answers
/// the Homepage screen's "can this audience use it?" question, with a
/// stand-in viewer for each audience.
pub async fn resolve(
    state: &AppState,
    viewer: &Viewer,
    reach: &Reach,
    choice: Choice,
) -> Result<Resolved, AuthError> {
    Ok(match choice {
        // Signing in is only on the main domain (step 48c), so another
        // site's visitors get its built-in homepage instead.
        Choice::SignIn if crate::web::ui::Ui::chosen_site() != crate::hub_site::HubSiteId::MAIN => {
            Resolved::Builtin
        }
        Choice::SignIn if *viewer == Viewer::Anonymous => Resolved::SignIn,
        Choice::SignIn => Resolved::Unusable,
        Choice::Builtin => Resolved::Builtin,
        Choice::Page(id) => match state.pages().by_id(viewer, PageId::new(id)).await? {
            Some(page) if !page.draft => Resolved::Page(Box::new(page)),
            _ => Resolved::Unusable,
        },
        Choice::Dashboard(id) => {
            match state
                .dashboards()
                .view(DashboardId::new(id), viewer, reach.at_home)
                .await?
            {
                Some(_) => Resolved::Go(dashboard_url(DashboardId::new(id))),
                None => Resolved::Unusable,
            }
        }
        // Apps live at their own address behind Caddy, so there is only
        // somewhere to send people once Bottleship is online.
        Choice::App(id) => match state.apps().get(AppId::new(id)).await? {
            Some(app)
                if reach.online
                    && may_see(&app.access.visibility(), viewer)
                    && (!app.home_only || reach.at_home) =>
            {
                Resolved::Go(site_link(reach, &app.address))
            }
            _ => Resolved::Unusable,
        },
        Choice::Site(id) => match state.sites().open_address(viewer, SiteId::new(id)).await? {
            Some(address) => Resolved::Go(site_link(reach, &address)),
            None => Resolved::Unusable,
        },
    })
}

/// `GET /`: the front door. A fresh install makes its first admin first.
pub async fn front_door(context: Context) -> Response {
    let state = &context.state;
    match state.auth.needs_first_admin().await {
        Err(error) => return server_error(error),
        Ok(true) => return redirect(SETUP),
        Ok(false) => {}
    }
    let (settings, viewer, reach) = match (
        state.auth.home_settings().await,
        state.sites().viewer_for(context.session.as_ref()).await,
        reach_of(&context).await,
    ) {
        (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => return server_error(error),
        (Ok(settings), Ok(viewer), Ok(reach)) => (settings, viewer, reach),
    };
    // Someone's own home board, then their group's (step s64, 64d).
    if let Some(session) = &context.session {
        match state
            .dashboards()
            .home_board(session, &viewer, reach.at_home)
            .await
        {
            Err(error) => return server_error(error),
            Ok(Some(board)) => return redirect(&dashboard_url(board)),
            Ok(None) => {}
        }
    }
    let audience = Audience::of(&viewer);
    let choice = audience.choice(&settings);
    match resolve(state, &viewer, &reach, choice).await {
        Err(error) => server_error(error),
        Ok(Resolved::Unusable) => fallback(&context, &viewer).await,
        Ok(resolved) => show(&context, &viewer, resolved).await,
    }
}

/// When a choice can't be used: Bottleship Home, or the sign-in screen for
/// someone who isn't signed in.
async fn fallback(context: &Context, viewer: &Viewer) -> Response {
    if *viewer == Viewer::Anonymous {
        redirect(SIGN_IN)
    } else {
        builtin_for(context, viewer).await
    }
}

async fn show(context: &Context, viewer: &Viewer, resolved: Resolved) -> Response {
    match resolved {
        Resolved::SignIn => redirect(SIGN_IN),
        Resolved::Builtin | Resolved::Unusable => builtin_for(context, viewer).await,
        Resolved::Page(page) => crate::web::pages::site_pages::draw(context, &page).await,
        Resolved::Go(address) => redirect(&address),
    }
}

/// `GET /home`: Bottleship Home for signed-in people, whatever `/` shows.
pub async fn builtin(context: Context) -> Response {
    if context.session.is_none() {
        return redirect(&sign_in_then(crate::web::pages::common::HOME_BUILTIN));
    }
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    builtin_for(&context, &viewer).await
}

async fn builtin_for(context: &Context, viewer: &Viewer) -> Response {
    match home_tiles(context, viewer).await {
        Err(error) => server_error(error),
        Ok((welcome, groups)) => {
            // Apps whose one-time password this person has not seen yet.
            let ready = match &context.session {
                Some(session) => {
                    let account = session.account_id().get();
                    context
                        .state
                        .db
                        .read(move |db| crate::onboarding::requests_of(db, account))
                        .await
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|request| request.has_password)
                        .map(|request| request.app_name)
                        .collect()
                }
                None => Vec::new(),
            };
            let pick = match homepage_box(context, viewer).await {
                Err(error) => return server_error(error),
                Ok(pick) => pick,
            };
            draw_builtin(viewer, &welcome, &groups, &ready, pick, crate::web::now())
        }
    }
}

/// The box to draw, if this viewer is asked for a homepage: whether there is
/// a dashboard to choose.
async fn homepage_box(context: &Context, viewer: &Viewer) -> Result<Option<bool>, AuthError> {
    if !asks_for_a_homepage(context, viewer).await? {
        return Ok(None);
    }
    let boards = context.state.dashboards().menu(viewer, true).await?;
    Ok(Some(!boards.is_empty()))
}

/// Whether this is an admin of a site whose homepage nobody has chosen.
async fn asks_for_a_homepage(context: &Context, viewer: &Viewer) -> Result<bool, AuthError> {
    Ok(*viewer == Viewer::Admin
        && Ui::chosen_site() == crate::hub_site::HubSiteId::MAIN
        && context.state.auth.homepage_unchosen().await?)
}

/// The box an admin sees on Home until a homepage is chosen.
fn pick_a_homepage(ui: &Ui, has_dashboard: bool) -> Markup {
    html! {
        section.empty-state.home-pick aria-labelledby="home-pick" {
            h2 #home-pick { (ui.t(Text::HomePickHeading)) }
            p { (ui.t(Text::HomePickBody)) }
            p.button-row {
                @if has_dashboard {
                    a.button href=(concat!("/admin/landing", "#homepage")) { (ui.t(Text::HomePickDashboard)) }
                } @else {
                    a.button href=(ADMIN_DASHBOARDS) { (ui.t(Text::HomePickMakeDashboard)) }
                }
                a.button.button-secondary href=(concat!("/admin/landing", "#build-your-own")) { (ui.t(Text::HomePickUpload)) }
            }
            p.hint { (ui.t(Text::HomePickOnlyAdmins)) }
        }
    }
}

/// One tile on Bottleship Home.
struct HomeTile {
    href: String,
    label: String,
    icon: Icon,
    kind: Kind,
}

/// The welcome message, and each switched-on group with what this person
/// may open in it. Pages, websites and apps come from the sidebar's own
/// list, so an admin's names, icons and hidden items carry over.
async fn home_tiles(
    context: &Context,
    viewer: &Viewer,
) -> Result<(String, Vec<(TileGroup, Vec<HomeTile>)>), AuthError> {
    let state = &context.state;
    let settings = state.auth.home_settings().await?;
    let wanted = TileGroup::parse_list(&settings.tiles);
    let reach = reach_of(context).await?;
    let found = candidates(state, viewer, &reach, crate::hub_site::HubSiteId::MAIN).await?;
    let rows = Sidebar::new(state.db.clone()).rows().await?;
    let entries = assemble(&found, &rows, viewer);
    let mut groups = Vec::new();
    for group in wanted {
        let tiles: Vec<HomeTile> = match group {
            TileGroup::Dashboards => state
                .dashboards()
                .menu(viewer, reach.at_home)
                .await?
                .into_iter()
                .map(|dashboard| HomeTile {
                    href: dashboard_url(dashboard.id),
                    label: dashboard.name,
                    icon: Icon::Ui(Kind::Dashboard.default_icon().into()),
                    kind: Kind::Dashboard,
                })
                .collect(),
            other => {
                let kind = match other {
                    TileGroup::Apps => Kind::App,
                    TileGroup::Sites => Kind::Site,
                    _ => Kind::Page,
                };
                entries
                    .iter()
                    .filter(|entry| entry.kind == kind)
                    .map(|entry| HomeTile {
                        href: entry.href.clone(),
                        label: entry.label.clone(),
                        icon: entry.icon.clone(),
                        kind: entry.kind,
                    })
                    .collect()
            }
        };
        if !tiles.is_empty() {
            groups.push((group, tiles));
        }
    }
    Ok((settings.welcome, groups))
}

fn group_heading(group: TileGroup) -> Text {
    match group {
        TileGroup::Apps => Text::HomeAppsHeading,
        TileGroup::Sites => Text::HomeSitesHeading,
        TileGroup::Pages => Text::HomePagesHeading,
        TileGroup::Dashboards => Text::HomeDashboardsHeading,
    }
}

fn draw_builtin(
    viewer: &Viewer,
    welcome: &str,
    groups: &[(TileGroup, Vec<HomeTile>)],
    ready: &[String],
    pick: Option<bool>,
    now: i64,
) -> Response {
    let ui = Ui::current();
    let welcome = welcome.replace("\r\n", "\n");
    let own = welcome.trim();
    // No welcome yet: the example says what the site is for. Only admins are
    // told it is an example, and where to write their own.
    let example = if own.is_empty() {
        // Someone signed in already has an account: no "ask for an invite".
        if ui.shell.signed_in() {
            (Ui::chosen_site() == crate::hub_site::HubSiteId::MAIN)
                .then(|| ui.t_with(Text::HomeExampleWelcomeMember, &ui.site_name))
        } else {
            example_welcome(&ui)
        }
    } else {
        None
    };
    let welcome = example.as_deref().unwrap_or(own);
    let example_note = example.is_some() && *viewer == Viewer::Admin;
    // The Default theme greets people by name.
    let greeted = is_default(&ui) && ui.shell.signed_in();
    let main = html! {
        div.home {
            @if let Some(has_dashboard) = pick { (pick_a_homepage(&ui, has_dashboard)) }
            @for app in ready {
                div.notice.notice-important {
                    p {
                        (ui.t_with(Text::HomeAppPasswordReady, app)) (' ')
                        a href=(concat!("/account", "#apps")) { (ui.t(Text::HomeAppPasswordReadyLink)) }
                    }
                }
            }
            @if greeted {
                header.home-hello {
                    h1 { (ui.t_with(home_services::greeting(home_services::hour_at(&ui, now)), &ui.shell.username)) }
                }
                @if !welcome.is_empty() { (welcome_words(welcome)) }
                @if example_note { (example_note_line(&ui)) }
            } @else {
            header.home-intro {
                h1 {
                    // Punk cuts the name into ransom-note letters (step 26):
                    // screen readers get the name whole, the letters are
                    // only drawn.
                    @if ui.scene_set().is_some() && crate::theme::scene::cuts_letters(&ui.theme) {
                        span.visually-hidden { (ui.site_name) }
                        span.ransom aria-hidden="true" {
                            @for letter in ui.site_name.chars() {
                                @if letter.is_whitespace() {
                                    span.ransom-gap { (' ') }
                                } @else {
                                    span.ransom-letter { (letter) }
                                }
                            }
                        }
                    } @else {
                        (ui.site_name)
                    }
                }
                @if !ui.tagline.is_empty() {
                    p.home-tagline { (ui.tagline) }
                }
                @if !welcome.is_empty() { (welcome_words(welcome)) }
                @if example_note { (example_note_line(&ui)) }
            }
            }
            @if groups.is_empty() {
                section.empty-state aria-labelledby="home-empty" {
                    h2 #home-empty { (ui.t(Text::HomeEmptyHeading)) }
                    p { (ui.t(Text::HomeEmptyBody)) }
                    @if *viewer == Viewer::Admin {
                        p { a href=(ADMIN_HOME) { (ui.t(Text::HomeEmptyAdminLink)) } }
                    }
                }
            }
            @for (group, tiles) in groups {
                section.home-group aria-labelledby=(format!("home-{}", group.key())) {
                    h2 id=(format!("home-{}", group.key())) { (ui.t(group_heading(*group))) }
                    ul.home-tiles {
                        @for tile in tiles {
                            li {
                                a.home-tile href=(tile.href) {
                                    (named_icon(&ui, tile.kind, &tile.label, &tile.icon))
                                    span { (tile.label) }
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    crate::web::ui::page(&ui, Text::NavHome, false, main)
}

/// The example welcome, with the site's name: what the site is, what is on
/// it, how to get an account and who to ask. The Homepage screen shows the
/// same words in its empty welcome box. Only for the main site: another
/// site Bottleship hosts may be a public website, where asking for an
/// invite would be wrong (Decided by Claude, 2026-11-26).
pub fn example_welcome(ui: &Ui) -> Option<String> {
    (Ui::chosen_site() == crate::hub_site::HubSiteId::MAIN)
        .then(|| ui.t_with(Text::HomeExampleWelcome, &ui.site_name))
}

/// The line under the example, for admins only.
fn example_note_line(ui: &Ui) -> Markup {
    html! {
        p.home-example-note {
            (ui.t(Text::HomeExampleNote)) (' ')
            a href=(ADMIN_LANDING) { (ui.t(Text::HomeExampleNoteLink)) }
        }
    }
}

fn welcome_words(welcome: &str) -> Markup {
    html! {
        div.home-welcome {
            @for paragraph in welcome.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
                p {
                    @for (index, line) in paragraph.lines().enumerate() {
                        @if index > 0 { br; }
                        (line)
                    }
                }
            }
        }
    }
}
