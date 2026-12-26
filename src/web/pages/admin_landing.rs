//! Settings -> Homepage: what `/` shows each kind of person (the homepage
//! plan, 2026-11-17, task 5). This replaced the 2026-11-13 decision that there is
//! no homepage: `/` is a real Home, and the front door itself is
//! `pages::home`. This page also keeps the admin's own Home (task 4).

use axum::response::Response;
use maud::{Markup, html};

use crate::access::{Access, Viewer};
use crate::apps::AppId;
use crate::auth::{AdminSession, AuthError, GroupId, HOME_WELCOME_MAX_CHARS, HomeSettings, Rank};
use crate::content::PageId;
use crate::dashboards::DashboardId;
use crate::dashboards::home_boards::{GroupHome, MAX_POSITION};
use crate::home::{Audience, Choice, TileGroup};
use crate::sites::SiteId;
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_LANDING, ADMIN_LANDING_AI_RULES, ADMIN_LANDING_GROUPS, ADMIN_LANDING_HTML,
    ADMIN_LANDING_MAKE, ADMIN_PAGE, answer, problem_for, redirect, server_error,
};
use crate::web::pages::home::{Resolved, reach_of, resolve};
use crate::web::shell::Reach;
use crate::web::text::Text;
use crate::web::ui::{
    Checkbox, NoticeKind, Problem, Ui, checkboxes, field_problem, hidden_field, notice, page,
    problem_list, screen_reader_context, secondary_button, submit_button,
};
use crate::web::{AppState, Context, Posted, now};

// ----- the settings page -----------------------------------------------------------

/// The words for an audience's row.
fn audience_label(audience: Audience) -> Text {
    match audience {
        Audience::Visitors => Text::HomeAudienceVisitors,
        Audience::Users => Text::RankUser,
        Audience::PowerUsers => Text::RankPowerUser,
        Audience::SuperUsers => Text::RankSuperUser,
        Audience::Admins => Text::LandingAdmins,
    }
}

/// Someone standing in for an audience, to ask "could they open this?".
/// A member in no group: something only for a group is offered to no rank
/// (group members still get it when it is chosen, through the access check).
fn stand_in(audience: Audience) -> Viewer {
    let member = |rank| Viewer::Member {
        rank,
        groups: Vec::new(),
    };
    match audience {
        Audience::Visitors => Viewer::Anonymous,
        Audience::Users => member(Rank::User),
        Audience::PowerUsers => member(Rank::PowerUser),
        Audience::SuperUsers => member(Rank::SuperUser),
        Audience::Admins => Viewer::Admin,
    }
}

/// One option in a choice list.
struct Offer {
    choice: Choice,
    label: String,
}

/// Everything an admin could point Home at, by kind, with its name.
struct Targets {
    pages: Vec<Offer>,
    dashboards: Vec<Offer>,
    apps: Vec<Offer>,
    sites: Vec<Offer>,
}

async fn targets(state: &AppState, who: &AdminSession) -> Result<Targets, AuthError> {
    let pages = state
        .pages()
        .in_site(crate::web::ui::Ui::chosen_site())
        .list(who)
        .await?
        .into_iter()
        .filter(|page| !page.draft)
        .map(|page| Offer {
            choice: Choice::Page(page.id.get()),
            label: page.title,
        })
        .collect();
    let dashboards = state
        .dashboards()
        .in_site(crate::web::ui::Ui::chosen_site())
        .all(who)
        .await?
        .into_iter()
        .map(|dashboard| Offer {
            choice: Choice::Dashboard(dashboard.id.get()),
            label: dashboard.name,
        })
        .collect();
    let apps = state
        .apps()
        .in_site(crate::web::ui::Ui::chosen_site())
        .list()
        .await?
        .into_iter()
        .map(|app| Offer {
            choice: Choice::App(app.id.get()),
            label: app.name,
        })
        .collect();
    let sites = state
        .sites()
        .in_hub_site(crate::web::ui::Ui::chosen_site())
        .list(who)
        .await?
        .into_iter()
        .map(|site| Offer {
            choice: Choice::Site(site.id.get()),
            label: site.address,
        })
        .collect();
    Ok(Targets {
        pages,
        dashboards,
        apps,
        sites,
    })
}

/// One audience's row, worked out: its options and whether its current
/// choice can be used.
struct Row {
    audience: Audience,
    current: Choice,
    /// The fixed choices first (sign-in screen, Bottleship Home, own Home).
    fixed: Vec<(Choice, Text)>,
    groups: Vec<(Text, Vec<Offer>)>,
    usable: bool,
    /// The chosen page is open to more people than this audience: in what
    /// words, and the page's number.
    wider: Option<(Text, i64)>,
}

/// Whom a page is open to beyond `audience`, in words; nothing when it is
/// open to no more than them. Visitors are everyone already.
fn open_beyond(access: &Access, audience: Audience) -> Option<Text> {
    let theirs = match audience {
        Audience::Visitors => return None,
        Audience::Users => 1,
        Audience::PowerUsers => 2,
        Audience::SuperUsers => 3,
        Audience::Admins => 4,
    };
    let (reach, says) = match access {
        Access::Everyone => (0, Text::HomePageOpenEveryone),
        Access::SignedIn | Access::RankAndAbove(Rank::User) => (1, Text::HomePageOpenSignedIn),
        Access::RankAndAbove(Rank::PowerUser) => (2, Text::HomePageOpenPowerUsers),
        Access::RankAndAbove(Rank::SuperUser) => (3, Text::HomePageOpenSuperUsers),
        // A group can hold anyone, also people of a lower rank.
        Access::Groups(groups) if !groups.is_empty() => (1, Text::HomePageOpenGroups),
        Access::Admins | Access::Groups(_) | Access::RankAndAbove(Rank::CoAdmin | Rank::Admin) => {
            return None;
        }
    };
    (reach < theirs).then_some(says)
}

async fn usable_for(
    state: &AppState,
    viewer: &Viewer,
    reach: &Reach,
    choice: Choice,
) -> Result<bool, AuthError> {
    Ok(!matches!(
        resolve(state, viewer, reach, choice).await?,
        Resolved::Unusable
    ))
}

async fn rows(
    state: &AppState,
    settings: &HomeSettings,
    targets: &Targets,
    reach: &Reach,
) -> Result<Vec<Row>, AuthError> {
    let mut rows = Vec::new();
    for audience in Audience::ALL {
        let viewer = stand_in(audience);
        let current = audience.choice(settings);
        let mut fixed = Vec::new();
        if audience.is_visitors() {
            fixed.push((Choice::SignIn, Text::HomeChoiceSignIn));
        }
        fixed.push((Choice::Builtin, Text::HomeChoiceBuiltin));
        let mut groups = Vec::new();
        for (heading, offers) in [
            (Text::HomePagesHeading, &targets.pages),
            (Text::HomeDashboardsHeading, &targets.dashboards),
            (Text::HomeAppsHeading, &targets.apps),
            (Text::HomeSitesHeading, &targets.sites),
        ] {
            let mut kept = Vec::new();
            for offer in offers {
                // Only what this audience could be given, plus whatever is
                // chosen now (so the form never changes it silently).
                if offer.choice.allowed_for(audience)
                    && (offer.choice == current
                        || usable_for(state, &viewer, reach, offer.choice).await?)
                {
                    kept.push(Offer {
                        choice: offer.choice,
                        label: offer.label.clone(),
                    });
                }
            }
            if !kept.is_empty() {
                groups.push((heading, kept));
            }
        }
        let usable = usable_for(state, &viewer, reach, current).await?;
        let mut wider = None;
        if let Choice::Page(id) = current
            && let Some(page) = state.pages().by_id(&Viewer::Admin, PageId::new(id)).await?
            // A draft opens for admins only, whatever it is set to.
            && !page.draft
        {
            wider = open_beyond(&page.access, audience).map(|says| (says, id));
        }
        rows.push(Row {
            audience,
            current,
            fixed,
            groups,
            usable,
            wider,
        });
    }
    Ok(rows)
}

/// What the admin typed in the welcome box when it was turned down.
struct Typed<'a> {
    welcome: &'a str,
    tiles: Vec<TileGroup>,
}

/// `GET /admin/landing`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    render(&who, &context, &[]).await
}

async fn render(who: &AdminSession, context: &Context, problems: &[Problem]) -> Response {
    render_with(who, context, problems, None).await
}

async fn render_with(
    who: &AdminSession,
    context: &Context,
    problems: &[Problem],
    typed: Option<Typed<'_>>,
) -> Response {
    let state = &context.state;
    let loaded = async {
        let settings = state
            .auth
            .in_site(crate::web::ui::Ui::chosen_site())
            .home_settings()
            .await?;
        let targets = targets(state, who).await?;
        let reach = reach_of(context).await?;
        let rows = rows(state, &settings, &targets, &reach).await?;
        let groups = state.dashboards().group_homes(who).await?;
        Ok::<_, AuthError>((settings, rows, groups, targets.dashboards))
    };
    let (settings, rows, groups, boards) = match loaded.await {
        Err(error) => return server_error(error),
        Ok(loaded) => loaded,
    };
    let backdrops = match backdrop_choices(context).await {
        Err(error) => return server_error(error),
        Ok(found) => found,
    };
    let ui = Ui::current();
    let said = context.query.get("notice");
    // A result is drawn in the part its address points at, or the reader is
    // moved past it.
    let at_landing = context.query.get("at") == Some(PART_LANDING);
    let at = part_said(said, at_landing);
    let said_in = |part: Said| (at == part).then(|| said_notice(&ui, said, at_landing));
    let (welcome, tiles) = match &typed {
        Some(typed) => (typed.welcome, typed.tiles.clone()),
        None => (
            settings.welcome.as_str(),
            TileGroup::parse_list(&settings.tiles),
        ),
    };
    // The visitors' row is the landing page; the rest are the homepage.
    let (visitors, members): (Vec<&Row>, Vec<&Row>) =
        rows.iter().partition(|row| row.audience.is_visitors());
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::LandingTitle), crate::web::ui::PageHead::lead(ui.t(Text::LandingIntro)).id("landing-title")))
        @if let Some(words) = said_in(Said::Top) { (words) }
        (problem_list(&ui, problems))
        div.landing-two {
            section.card.part aria-labelledby="landing" {
                h2 #landing { (ui.t(Text::LandingPageHeading)) }
                p.hint { (ui.t(Text::LandingPageHint)) }
                @if let Some(words) = said_in(Said::Landing) { (words) }
                @for row in &visitors {
                    (landing_form(&ui, row))
                }
                (make_a_landing_page(&ui))
                details #backdrops open[said == Some("backdrops")] {
                    summary { (ui.t(Text::BackdropsHeading)) }
                    (backdrops_body(&ui, &backdrops, said == Some("backdrops")))
                }
            }
            section.card.part aria-labelledby="homepage" {
                h2 #homepage { (ui.t(Text::HomepageHeading)) }
                p.hint { (ui.t(Text::HomepageHint)) }
                form method="post" action=(ADMIN_LANDING) novalidate {
                    (hidden_field("part", PART_HOMEPAGE))
                    // Two narrow columns: it stays a table in half a screen.
                    (table_box("homepage", html! {
                        table.landing-ranks {
                            thead {
                                tr {
                                    th scope="col" { (ui.t(Text::ColumnRole)) }
                                    th scope="col" { (ui.t(Text::HomepageHeading)) }
                                }
                            }
                            tbody {
                                @for row in &members {
                                    (audience_row(&ui, row))
                                }
                            }
                        }
                    }))
                    (submit_button(&ui, Text::HomepageSaveButton))
                }
                (make_a_homepage(&ui, said_in(Said::Homepage)))
                details open[welcome_problem(problems).is_some()] {
                    summary { (ui.t(Text::HomepageBuiltinSettings)) }
                    (builtin_form(&ui, welcome, &tiles, problems))
                }
                details #group-homes open[said == Some("group")] {
                    summary #group-homes-title { (ui.t(Text::GroupHomesHeading)) }
                    @if let Some(words) = said_in(Said::Groups) { (words) }
                    (group_homes_body(&ui, &groups, &boards))
                }
            }
        }
    };
    page(&ui, Text::LandingTitle, !problems.is_empty(), main)
}

/// Which part of the screen a form is from. None: the whole of the old form.
const PART_LANDING: &str = "landing";
const PART_HOMEPAGE: &str = "homepage";
const PART_BUILTIN: &str = "builtin";

/// "Show it to" for one upload that is everyone's homepage.
const SIGNED_IN: &str = "home_signed_in";

/// Where on the screen a result belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Top,
    Landing,
    Homepage,
    Groups,
}

/// `at_landing`: an upload's result is about the landing page.
fn part_said(said: Option<&str>, at_landing: bool) -> Said {
    match said {
        Some("page_made" | "page_refused") => Said::Landing,
        Some("html_made" | "html_refused" | "html_missing") if at_landing => Said::Landing,
        Some("html_made" | "html_refused" | "html_missing") => Said::Homepage,
        Some("group") => Said::Groups,
        _ => Said::Top,
    }
}

fn said_notice(ui: &Ui, said: Option<&str>, at_landing: bool) -> Markup {
    let (kind, words) = match said {
        Some("saved" | "group") => (NoticeKind::Done, Text::LandingSavedNotice),
        Some("html_made") if at_landing => (NoticeKind::Done, Text::LandingPageMade),
        Some("html_made") => (NoticeKind::Done, Text::LandingHtmlMade),
        Some("html_refused") => (NoticeKind::Important, Text::LandingHtmlRefused),
        Some("html_missing") => (NoticeKind::Important, Text::LandingHtmlMissing),
        Some("page_made") => (NoticeKind::Done, Text::LandingPageMade),
        Some("page_refused") => (NoticeKind::Important, Text::LandingPageNotMade),
        _ => return html! {},
    };
    notice(ui, kind, words)
}

/// Landing page off or on, and what it is.
fn landing_form(ui: &Ui, row: &Row) -> Markup {
    let off = row.current == Choice::SignIn;
    let shown = if off { Choice::Builtin } else { row.current };
    let current = shown.word();
    let name = row.audience.field();
    let warning_id = format!("{name}-warning");
    // Signing in is only on the main domain: another site without a landing
    // page shows its Bottleship Home.
    let off_says = if on_main_site() {
        Text::LandingOff
    } else {
        Text::LandingOffSite
    };
    html! {
        form.landing-form method="post" action=(ADMIN_LANDING) novalidate {
            (hidden_field("part", PART_LANDING))
            fieldset.field {
                legend.label { (ui.t(Text::LandingBefore)) }
                div.choice {
                    input type="radio" id="landing_off" name="landing" value="off" checked[off];
                    label for="landing_off" { (ui.t(off_says)) }
                }
                div.choice {
                    input type="radio" id="landing_on" name="landing" value="on" checked[!off];
                    label for="landing_on" { (ui.t(Text::LandingOn)) }
                }
            }
            // The stylesheet hides it while "off" is ticked.
            div.field.landing-choice {
                label.label for=(name) { (ui.t(Text::LandingChoice)) }
                select.text-input id=(name) name=(name)
                    aria-describedby=[(!row.usable).then_some(warning_id.as_str())] {
                    @for (choice, text) in &row.fixed {
                        @if *choice != Choice::SignIn {
                            @let word = choice.word();
                            option value=(word) selected[word == current] { (ui.t(*text)) }
                        }
                    }
                    (offer_groups(ui, row, &current))
                }
                p.hint { (ui.t(Text::LandingChoiceHint)) }
                @if !row.usable {
                    p.hint #(warning_id) { (ui.t(Text::HomeChoiceUnusableVisitors)) }
                }
            }
            (submit_button(ui, Text::LandingSaveButton))
        }
    }
}

fn on_main_site() -> bool {
    Ui::chosen_site() == crate::hub_site::HubSiteId::MAIN
}

/// The ready-made pages and your own HTML, chosen as the landing page.
fn make_a_landing_page(ui: &Ui) -> Markup {
    html! {
        h3 { (ui.t(Text::LandingMake)) }
        p.hint { (ui.t(Text::LandingMakeHint)) }
        form method="post" action=(ADMIN_LANDING_MAKE) {
            p.button-row {
                @if on_main_site() {
                    button.button.button-secondary type="submit" name="page" value="signin" {
                        (ui.t(Text::LandingMakeSignIn))
                    }
                }
                button.button.button-secondary type="submit" name="page" value="information" {
                    (ui.t(Text::LandingMakeInformation))
                }
            }
        }
        form method="post" action=(ADMIN_LANDING_HTML) enctype="multipart/form-data" novalidate {
            (hidden_field("audience", Audience::Visitors.field()))
            div.field {
                label.label for="landing_page_file" { (ui.t(Text::LandingOwnFile)) }
                p.hint #landing_page_file-hint { (ui.t(Text::LandingHtmlFileHint)) }
                input.text-input type="file" id="landing_page_file" name="html_file" accept=".html,.htm,.zip" aria-describedby="landing_page_file-hint";
            }
            (secondary_button(ui, Text::LandingHtmlButton, None))
        }
    }
}

/// Your own HTML as a homepage (#524 task 7), and the rules to give an AI
/// that writes it.
fn make_a_homepage(ui: &Ui, said: Option<Markup>) -> Markup {
    html! {
        h3 #build-your-own { (ui.t(Text::HomepageMake)) }
        @if let Some(words) = said { (words) }
        form method="post" action=(ADMIN_LANDING_HTML) enctype="multipart/form-data" novalidate {
            div.field {
                label.label for="landing_html_file" { (ui.t(Text::LandingOwnFile)) }
                p.hint #landing_html_file-hint { (ui.t(Text::LandingHtmlFileHint)) }
                input.text-input type="file" id="landing_html_file" name="html_file" accept=".html,.htm,.zip" aria-describedby="landing_html_file-hint";
            }
            div.field {
                label.label for="landing_html_for" { (ui.t(Text::LandingHtmlFor)) }
                p.hint #landing_html_for-hint { (ui.t(Text::LandingHtmlForHint)) }
                select.text-input id="landing_html_for" name="audience" aria-describedby="landing_html_for-hint" {
                    option value=(SIGNED_IN) { (ui.t(Text::HomepageEveryone)) }
                    @for audience in Audience::ALL {
                        @if !audience.is_visitors() {
                            option value=(audience.field()) { (ui.t(audience_label(audience))) }
                        }
                    }
                }
            }
            (secondary_button(ui, Text::LandingHtmlButton, None))
        }
        details {
            summary { (ui.t(Text::LandingAiHeading)) }
            p.hint { (ui.t(Text::LandingAiHint)) }
            textarea.text-input readonly rows="6" id="landing_ai_rules" aria-label=(ui.t(Text::LandingAiHeading)) { (crate::sites::ai_help::RULES) }
            p { a.button.button-secondary href=(ADMIN_LANDING_AI_RULES) download { (ui.t(Text::LandingAiDownload)) } }
        }
    }
}

fn welcome_problem(problems: &[Problem]) -> Option<Text> {
    problem_for(problems, "home_welcome")
}

/// Bottleship Home: the welcome message and which groups it lists.
fn builtin_form(ui: &Ui, welcome: &str, tiles: &[TileGroup], problems: &[Problem]) -> Markup {
    let problem = welcome_problem(problems);
    let tile_boxes: Vec<Checkbox> = TileGroup::ALL
        .into_iter()
        .map(|group| Checkbox {
            value: group.key().to_string(),
            label: ui.t(tile_label(group)).into_owned(),
            checked: tiles.contains(&group),
        })
        .collect();
    html! {
        form method="post" action=(ADMIN_LANDING) novalidate {
            (hidden_field("part", PART_BUILTIN))
            div.field.field-has-problem[problem.is_some()] {
                label.label for="home_welcome" { (ui.t(Text::HomeWelcomeLabel)) }
                p.hint #home_welcome-hint { (ui.t(Text::HomeWelcomeHint { max: HOME_WELCOME_MAX_CHARS })) }
                @if let Some(problem) = problem {
                    (field_problem(ui, Some("home_welcome-problem"), problem))
                }
                textarea.text-input #home_welcome name="home_welcome" rows="8"
                    placeholder=[crate::web::pages::home::example_welcome(ui)]
                    aria-describedby="home_welcome-hint" { (welcome) }
            }
            (checkboxes(ui, "home_tiles", Text::HomeTilesLegend, &tile_boxes, Text::HomeTilesLegend))
            (submit_button(ui, Text::HomepageWelcomeSaveButton))
        }
    }
}

/// `GET /admin/landing/ai-rules`: the rule sheet, as `AGENTS.md`.
pub async fn ai_rules(_who: AdminSession) -> Response {
    use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
    use axum::response::IntoResponse;
    (
        [
            (CONTENT_TYPE, crate::sites::ai_help::RULES_TYPE.to_string()),
            (
                CONTENT_DISPOSITION,
                crate::sites::ai_help::rules_disposition(),
            ),
            (CACHE_CONTROL, "no-store".to_string()),
        ],
        crate::sites::ai_help::RULES,
    )
        .into_response()
}

/// `POST /admin/landing/make`: a ready-made page, chosen as the landing page.
pub async fn make(who: AdminSession, posted: Posted) -> Response {
    use crate::web::pages::admin_pages::{ReadyPage, make_ready_page};
    let Posted { context, answers } = posted;
    let ready = match answer(&answers, "page") {
        "signin" => ReadyPage::SignIn,
        "information" => ReadyPage::Information,
        _ => return redirect(ADMIN_LANDING),
    };
    let id = match make_ready_page(&who, &context, ready).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(&[ADMIN_LANDING, "?notice=page_refused#landing"].concat()),
        Ok(Some(id)) => id,
    };
    let site = context
        .state
        .auth
        .in_site(crate::web::ui::Ui::chosen_site());
    let mut settings = match site.home_settings().await {
        Err(error) => return server_error(error),
        Ok(settings) => settings,
    };
    settings.visitors = Choice::Page(id.get()).word();
    match site
        .set_home_settings(&who, settings, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect(&[ADMIN_LANDING, "?notice=page_made#landing"].concat()),
    }
}

/// Who may open a page uploaded for `audience`: them, and the ranks above.
/// Choosing a page for someone never changes it.
fn uploaded_access(audience: Audience) -> crate::access::Access {
    use crate::access::Access;
    match audience {
        Audience::Visitors => Access::Everyone,
        Audience::Users => Access::SignedIn,
        Audience::PowerUsers => Access::RankAndAbove(Rank::PowerUser),
        Audience::SuperUsers => Access::RankAndAbove(Rank::SuperUser),
        Audience::Admins => Access::Admins,
    }
}

/// Stores an upload as the new page's HTML, shown full screen, with nothing
/// of Bottleship around it. False if it was turned down.
async fn store_upload(
    who: &AdminSession,
    context: &Context,
    id: crate::content::PageId,
    title: String,
    upload: crate::sites::Upload,
) -> Result<bool, AuthError> {
    let stored = context
        .sites()
        .upload_page_html(who, id.get(), title, upload, context.from, now())
        .await?;
    if !matches!(stored, crate::sites::pages::PageUploadOutcome::Uploaded(_)) {
        return Ok(false);
    }
    context
        .pages()
        .set_html(who, id, true, false, context.from, now())
        .await
}

/// `POST /admin/landing/html`: your own HTML (a file or a zip with
/// `index.html`) becomes a full-screen page open to the audience asked for,
/// and is chosen as Home for them, in one step.
pub async fn upload_html(who: AdminSession, uploaded: crate::web::UploadedSite) -> Response {
    use crate::content::{Layout, PageForm, SaveOutcome};
    let crate::web::UploadedSite {
        context,
        answers,
        file,
    } = uploaded;
    let asked = answer(&answers, "audience");
    let visitors = asked == Audience::Visitors.field();
    let back = |word: &str| {
        if visitors {
            redirect(&[ADMIN_LANDING, "?notice=", word, "&at=landing#landing"].concat())
        } else {
            redirect(&crate::home::build_your_own_address(word))
        }
    };
    let audiences: Vec<Audience> = Audience::ALL
        .into_iter()
        .filter(|audience| {
            audience.field() == asked || (asked == SIGNED_IN && !audience.is_visitors())
        })
        .collect();
    if audiences.is_empty() {
        return back("html_missing");
    }
    let Some(upload) = file else {
        return back("html_missing");
    };
    let title = Ui::current().t(Text::LandingHtmlPageTitle).into_owned();
    let pages = context.pages();
    let mut made = None;
    let base = crate::content::slugify(&title);
    for attempt in 1..=20 {
        let slug = if attempt == 1 || base.is_empty() {
            String::new()
        } else {
            format!("{base}-{attempt}")
        };
        let form = PageForm {
            title: title.clone(),
            slug,
            body: String::new(),
            layout: Layout::Plain,
            draft: false,
            // The first is the lowest rank the page is chosen for.
            access: uploaded_access(audiences[0]),
            description: String::new(),
        };
        match pages.create(&who, form, false, context.from, now()).await {
            Err(error) => return server_error(error),
            Ok(SaveOutcome::Saved(id)) => {
                made = Some(id);
                break;
            }
            Ok(SaveOutcome::SlugTaken) => continue,
            Ok(SaveOutcome::Refused(_) | SaveOutcome::Gone) => return back("html_refused"),
        }
    }
    let Some(id) = made else {
        return back("html_refused");
    };
    let stored = store_upload(&who, &context, id, title, upload).await;
    if !matches!(stored, Ok(true))
        && let Err(error) = super::admin_page_html::remove_unfilled(&who, &context, id).await
    {
        return server_error(error);
    }
    match stored {
        Err(error) => return server_error(error),
        Ok(false) => return back("html_refused"),
        Ok(true) => {}
    }
    // Choose it for that audience, leaving the others as they are.
    let site = context
        .state
        .auth
        .in_site(crate::web::ui::Ui::chosen_site());
    let mut settings = match site.home_settings().await {
        Err(error) => return server_error(error),
        Ok(settings) => settings,
    };
    let word = Choice::Page(id.get()).word();
    for audience in audiences {
        let word = word.clone();
        match audience {
            Audience::Visitors => settings.visitors = word,
            Audience::Users => settings.users = word,
            Audience::PowerUsers => settings.power_users = word,
            Audience::SuperUsers => settings.super_users = word,
            Audience::Admins => settings.admins = word,
        }
    }
    if let Err(error) = site
        .set_home_settings(&who, settings, context.from, now())
        .await
    {
        return server_error(error);
    }
    if !visitors && let Err(error) = site.homepage_chosen(&who).await {
        return server_error(error);
    }
    back("html_made")
}

/// What the backdrops section shows (#461).
struct Backdrops {
    /// Every library to offer: the connections' and those already ticked.
    offered: Vec<crate::home::backdrops::Library>,
    ticked: Vec<(i64, String)>,
    unreachable: Vec<String>,
    any_connection: bool,
    kept: i64,
}

/// A library's value in the form: `<connection>:<library>`.
fn library_value(connection: i64, library: &str) -> String {
    format!("{connection}:{library}")
}

/// The libraries on offer and those ticked. Libraries of a connection that
/// didn't answer stay on offer while ticked, so saving never drops them.
async fn backdrop_choices(context: &Context) -> Result<Backdrops, AuthError> {
    let state = &context.state;
    let site = Ui::chosen_site();
    let (mut offered, unreachable) =
        crate::home::backdrops::libraries(&state.db, &state.auth.widget_sealer())
            .await
            .map_err(AuthError::Db)?;
    let (chosen, (kept, _)) = state
        .db
        .read(move |db| {
            Ok((
                crate::home::backdrops::chosen(db, site)?,
                crate::home::backdrops::count(db, site)?,
            ))
        })
        .await
        .map_err(AuthError::Db)?;
    let connection_names: Vec<(i64, String)> = offered
        .iter()
        .map(|library| (library.connection, library.connection_name.clone()))
        .collect();
    for (connection, library, name) in &chosen {
        if !offered
            .iter()
            .any(|offer| offer.connection == *connection && offer.id == *library)
        {
            offered.push(crate::home::backdrops::Library {
                connection: *connection,
                connection_name: connection_names
                    .iter()
                    .find(|(id, _)| id == connection)
                    .map(|(_, name)| name.clone())
                    .or_else(|| unreachable.first().map(|gone| gone.connection_name.clone()))
                    .unwrap_or_default(),
                id: library.clone(),
                name: name.clone(),
            });
        }
    }
    Ok(Backdrops {
        any_connection: !offered.is_empty() || !unreachable.is_empty(),
        offered,
        ticked: chosen
            .into_iter()
            .map(|(connection, library, _)| (connection, library))
            .collect(),
        unreachable: unreachable
            .into_iter()
            .map(|gone| gone.connection_name)
            .collect(),
        kept,
    })
}

fn backdrops_body(ui: &Ui, found: &Backdrops, saved: bool) -> Markup {
    let boxes: Vec<Checkbox> = found
        .offered
        .iter()
        .map(|library| Checkbox {
            value: library_value(library.connection, &library.id),
            label: library.label(),
            checked: found
                .ticked
                .iter()
                .any(|(connection, id)| *connection == library.connection && *id == library.id),
        })
        .collect();
    html! {
            p.hint { (ui.t(Text::BackdropsIntro)) }
            @if saved {
                (notice(ui, NoticeKind::Done, Text::BackdropsSavedNotice))
            }
            @if !found.any_connection {
                p { (crate::web::ui::linked(ui, Text::BackdropsNoConnections, crate::web::pages::common::ADMIN_CONNECTIONS)) }
            } @else {
                @for name in &found.unreachable {
                    p.hint { (ui.t_with(Text::BackdropsUnreachable, name)) }
                }
                @if !found.ticked.is_empty() {
                    p { (ui.t(Text::BackdropsKept { count: found.kept })) }
                }
                form method="post" action=(crate::web::pages::common::ADMIN_LANDING_BACKDROPS) novalidate {
                    (checkboxes(ui, "library", Text::BackdropsLegend, &boxes, Text::BackdropsNone))
                    (submit_button(ui, Text::BackdropsSaveButton))
                }
            }
    }
}

/// `POST /admin/landing/backdrops` (#461): ticks the libraries sent (only
/// those on offer), then fetches pictures in the background.
pub async fn save_backdrops(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let found = match backdrop_choices(&context).await {
        Err(error) => return server_error(error),
        Ok(found) => found,
    };
    let sent: Vec<&str> = answers.all("library").collect();
    let picked: Vec<crate::home::backdrops::Library> = found
        .offered
        .into_iter()
        .filter(|library| sent.contains(&library_value(library.connection, &library.id).as_str()))
        .collect();
    let site = Ui::chosen_site();
    if let Err(error) = context
        .state
        .db
        .call(move |db| crate::home::backdrops::choose(db, site, &picked))
        .await
    {
        return server_error(AuthError::Db(error));
    }
    crate::home::backdrops::refresh_soon(
        context.state.db.clone(),
        context.state.auth.widget_sealer(),
        site,
    );
    redirect(&[ADMIN_LANDING, "?notice=backdrops#backdrops"].concat())
}

/// Home boards for groups (step s64, 64d).
fn group_homes_body(ui: &Ui, groups: &[GroupHome], boards: &[Offer]) -> Markup {
    html! {
            p.hint { (ui.t(Text::GroupHomesIntro)) }
            @if groups.is_empty() {
                p { (ui.t(Text::GroupHomesNoGroups)) }
            } @else {
                (table_box("group-homes-title", html! {
                    table.stack {
                        thead {
                            tr {
                                th scope="col" { (ui.t(Text::ColumnGroup)) }
                                th scope="col" { (ui.t(Text::ColumnLandsOn)) }
                                th scope="col" { (ui.t(Text::GroupHomesOrder)) }
                                th scope="col" { span.visually-hidden { (ui.t(Text::GroupHomesSave)) } }
                            }
                        }
                        tbody {
                            @for group in groups {
                                (group_home_row(ui, group, boards))
                            }
                        }
                    }
                }))
            }
    }
}

/// One group's own small form: a form with every group's answers would be
/// longer than Bottleship reads.
fn group_home_row(ui: &Ui, group: &GroupHome, boards: &[Offer]) -> Markup {
    let id = group.group.get();
    let (form, board, order) = (
        format!("group-home-{id}"),
        format!("group-board-{id}"),
        format!("group-order-{id}"),
    );
    html! {
        tr {
            th scope="row" { (group.name) }
            td data-label=(ui.t(Text::ColumnLandsOn)) {
                label.visually-hidden for=(board) {
                    (crate::web::ui::row_box_name(ui, Text::ColumnLandsOn, &group.name))
                }
                select.text-input id=(board) name="board" form=(form) {
                    option value="" selected[group.board.is_none()] { (ui.t(Text::GroupHomesNone)) }
                    @for offer in boards {
                        @if let Choice::Dashboard(id) = offer.choice {
                            option value=(id) selected[group.board == Some(DashboardId::new(id))] { (offer.label) }
                        }
                    }
                }
            }
            td data-label=(ui.t(Text::GroupHomesOrder)) {
                label.visually-hidden for=(order) {
                    (crate::web::ui::row_box_name(ui, Text::GroupHomesOrder, &group.name))
                }
                input.text-input #(order) type="number" name="order" form=(form) value=(group.position) min="1" max=(MAX_POSITION);
            }
            td {
                form #(form) method="post" action=(ADMIN_LANDING_GROUPS) {
                    (hidden_field("group", &id.to_string()))
                    (secondary_button(ui, Text::GroupHomesSave, Some((Text::ForName, &group.name))))
                }
            }
        }
    }
}

/// `POST /admin/landing/groups`: one group's home board.
pub async fn save_groups(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let number = |field: &str| answer(&answers, field).parse::<i64>().ok();
    let board = match answer(&answers, "board") {
        "" => Some(None),
        _ => number("board").map(|id| Some(DashboardId::new(id))),
    };
    let (Some(group), Some(board)) = (number("group"), board) else {
        return redirect(ADMIN_LANDING);
    };
    match context
        .state
        .dashboards()
        .save_group_home(
            &who,
            GroupId::new(group),
            board,
            number("order").unwrap_or(1),
            context.from,
            now(),
        )
        .await
    {
        Err(error) => server_error(error),
        Ok(false) => redirect(ADMIN_LANDING),
        Ok(true) => redirect(&[ADMIN_LANDING, "?notice=group#group-homes"].concat()),
    }
}

fn tile_label(group: TileGroup) -> Text {
    match group {
        TileGroup::Apps => Text::HomeAppsHeading,
        TileGroup::Sites => Text::HomeSitesHeading,
        TileGroup::Pages => Text::HomePagesHeading,
        TileGroup::Dashboards => Text::HomeDashboardsHeading,
    }
}

fn audience_row(ui: &Ui, row: &Row) -> Markup {
    let name = row.audience.field();
    let warning_id = format!("{name}-warning");
    let current = row.current.word();
    html! {
        tr {
            th scope="row" { label for=(name) { (ui.t(audience_label(row.audience))) } }
            td {
                select.text-input id=(name) name=(name)
                    aria-describedby=[(!row.usable).then_some(warning_id.as_str())] {
                    @for (choice, text) in &row.fixed {
                        @let word = choice.word();
                        option value=(word) selected[word == current] { (ui.t(*text)) }
                    }
                    (offer_groups(ui, row, &current))
                }
                @if let Some((says, id)) = row.wider {
                    p.hint {
                        (ui.t(says)) (' ')
                        a href=(format!("{}?id={id}", ADMIN_PAGE)) {
                            (ui.t(Text::HomePageChangeAccess))
                            (screen_reader_context(ui, Text::ForName, &ui.t(audience_label(row.audience))))
                        }
                    }
                }
                @if !row.usable {
                    p.hint #(warning_id) { (ui.t(Text::HomeChoiceUnusable)) }
                }
            }
        }
    }
}

/// A row's pages, dashboards, apps and subdomains, each under its heading.
fn offer_groups(ui: &Ui, row: &Row, current: &str) -> Markup {
    html! {
        @for (heading, offers) in &row.groups {
            optgroup label=(ui.t(*heading)) {
                @for offer in offers {
                    @let word = offer.choice.word();
                    option value=(word) selected[word == current] { (offer.label) }
                }
            }
        }
    }
}

/// Reads one audience's answer. A word Bottleship doesn't know, a kind not
/// allowed for them, or a number that names nothing is their default: a
/// tampered form can't point anywhere strange.
async fn chosen(
    state: &AppState,
    who: &AdminSession,
    audience: Audience,
    word: &str,
) -> Result<Choice, AuthError> {
    let Some(choice) = Choice::from_word(word).filter(|choice| choice.allowed_for(audience)) else {
        return Ok(audience.default_choice());
    };
    let exists = match choice {
        Choice::SignIn | Choice::Builtin => true,
        Choice::Page(id) => state
            .pages()
            .in_site(crate::web::ui::Ui::chosen_site())
            .get(who, PageId::new(id))
            .await?
            .is_some(),
        Choice::Dashboard(id) => state
            .dashboards()
            .in_site(crate::web::ui::Ui::chosen_site())
            .all(who)
            .await?
            .iter()
            .any(|dashboard| dashboard.id == DashboardId::new(id)),
        Choice::App(id) => state
            .apps()
            .in_site(crate::web::ui::Ui::chosen_site())
            .get(AppId::new(id))
            .await?
            .is_some(),
        Choice::Site(id) => state
            .sites()
            .in_hub_site(crate::web::ui::Ui::chosen_site())
            .site(who, SiteId::new(id))
            .await?
            .is_some(),
    };
    Ok(if exists {
        choice
    } else {
        audience.default_choice()
    })
}

/// `POST /admin/landing`: one part of the screen changes only what it holds.
/// Without a part it is the whole form, as before.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let state = &context.state;
    let part = answer(&answers, "part");
    let all = part.is_empty();
    let welcome = answer(&answers, "home_welcome").replace("\r\n", "\n");
    let tiles: Vec<TileGroup> = TileGroup::ALL
        .into_iter()
        .filter(|group| answers.all("home_tiles").any(|word| word == group.key()))
        .collect();
    let builtin = all || part == PART_BUILTIN;
    if builtin && welcome.chars().count() > HOME_WELCOME_MAX_CHARS {
        let problems = [Problem {
            field: "home_welcome",
            text: Text::HomeWelcomeTooLong {
                max: HOME_WELCOME_MAX_CHARS,
            },
        }];
        let typed = Typed {
            welcome: &welcome,
            tiles,
        };
        return render_with(&who, &context, &problems, Some(typed)).await;
    }
    let site = state.auth.in_site(crate::web::ui::Ui::chosen_site());
    let mut wanted = match site.home_settings().await {
        Err(error) => return server_error(error),
        Ok(settings) => settings,
    };
    for audience in Audience::ALL {
        let asked = if audience.is_visitors() {
            all || part == PART_LANDING
        } else {
            all || part == PART_HOMEPAGE
        };
        if !asked {
            continue;
        }
        let mut choice =
            match chosen(state, &who, audience, answer(&answers, audience.field())).await {
                Err(error) => return server_error(error),
                Ok(choice) => choice,
            };
        if part == PART_LANDING {
            // Off is the sign-in screen, whatever the list says; on is never it.
            choice = match answer(&answers, "landing") {
                "on" if choice == Choice::SignIn => Choice::Builtin,
                "on" => choice,
                _ => Choice::SignIn,
            };
        }
        let word = choice.word();
        match audience {
            Audience::Visitors => wanted.visitors = word,
            Audience::Users => wanted.users = word,
            Audience::PowerUsers => wanted.power_users = word,
            Audience::SuperUsers => wanted.super_users = word,
            Audience::Admins => wanted.admins = word,
        }
    }
    if builtin {
        wanted.welcome = welcome.trim().to_string();
        wanted.tiles = TileGroup::list(&tiles);
    }
    if let Err(error) = site
        .set_home_settings(&who, wanted, context.from, now())
        .await
    {
        return server_error(error);
    }
    if (all || part == PART_HOMEPAGE)
        && let Err(error) = site.homepage_chosen(&who).await
    {
        return server_error(error);
    }
    redirect(&format!("{}?notice=saved", ADMIN_LANDING))
}
