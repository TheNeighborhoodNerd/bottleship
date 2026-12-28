//! Template pages in the admin backend (roadmap step 10, f80): the list,
//! making a page from a template, filling it in, its pictures, moving and
//! deleting.

use axum::response::Response;
use maud::{Markup, html};

use crate::access::Access;
use crate::auth::{AdminSession, GroupInfo};
use crate::content::body::{HEADING_MARK, LIST_MARK, SMALL_HEADING_MARK};
use crate::content::{
    Layout, MAX_BODY_BYTES, MAX_DESCRIPTION_CHARS, MAX_PICTURE_BYTES, MAX_SLUG_CHARS,
    MAX_TITLE_CHARS, PageForm, PageId, PageInfo, PageRefused, PictureInfo, PictureRefused,
    SaveOutcome,
};
use crate::web::form::FormAnswers;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_dashboards::{
    DASHBOARD_ACCESS, access_from, access_select, access_word, group_boxes, groups_of,
};
use crate::web::pages::admin_sites::access_short;
use crate::web::pages::common::{
    ADMIN_PAGE, ADMIN_PAGE_DELETE, ADMIN_PAGE_MOVE, ADMIN_PAGE_PICTURE_DELETE, ADMIN_PAGES,
    ADMIN_SETTINGS_NOT_FOUND, answer, button_with_value, problem_for, redirect, server_error,
};
use crate::web::pages::row_order;
use crate::web::pages::site_pages::page_url;
use crate::web::text::Text;
use crate::web::ui::{
    NoticeKind, Problem, Ui, field_problem as one_field_problem, hidden_field, notice, page,
    problem_list, screen_reader_context, secondary_button, submit_button,
};
use crate::web::{Context, Posted, Uploaded, now};

/// The templates, in the order offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Template {
    Help,
    Faq,
    Privacy,
    Blank,
    /// #461: full-screen HTML pages for Home, with the sign-in box.
    SignIn,
    Welcome,
}

impl Template {
    const ALL: [Template; 6] = [
        Self::Help,
        Self::Faq,
        Self::Privacy,
        Self::Blank,
        Self::SignIn,
        Self::Welcome,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Help => "help",
            Self::Faq => "faq",
            Self::Privacy => "privacy",
            Self::Blank => "blank",
            Self::SignIn => "sign-in",
            Self::Welcome => "welcome",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|template| template.key() == key)
    }

    fn name(self) -> Text {
        match self {
            Self::Help => Text::TemplateHelp,
            Self::Faq => Text::TemplateFaq,
            Self::Privacy => Text::TemplatePrivacy,
            Self::Blank => Text::TemplateBlank,
            Self::SignIn => Text::TemplateSignIn,
            Self::Welcome => Text::TemplateWelcome,
        }
    }

    fn hint(self) -> Option<Text> {
        match self {
            Self::SignIn => Some(Text::TemplateSignInHint),
            Self::Welcome => Some(Text::TemplateWelcomeHint),
            _ => None,
        }
    }

    /// Whether the page starts as HTML of its own, shown full screen.
    fn is_html(self) -> bool {
        matches!(self, Self::SignIn | Self::Welcome)
    }

    /// The layout, title and starting text a new page gets. The privacy
    /// page says how many days the activity log is kept, from Settings.
    fn starts_as(self, activity_days: i64) -> (Layout, Text, Option<Text>) {
        match self {
            Self::Help => (
                Layout::Help,
                Text::TemplateHelpTitle,
                Some(Text::TemplateHelpBody),
            ),
            Self::Faq => (
                Layout::Faq,
                Text::TemplateFaqTitle,
                Some(Text::TemplateFaqBody),
            ),
            Self::Privacy => (
                Layout::Help,
                Text::TemplatePrivacyTitle,
                Some(Text::TemplatePrivacyBody {
                    days: activity_days,
                }),
            ),
            Self::Blank => (Layout::Plain, Text::TemplateBlankTitle, None),
            Self::SignIn => (Layout::Plain, Text::TemplateSignInTitle, None),
            Self::Welcome => (Layout::Plain, Text::TemplateWelcomeTitle, None),
        }
    }
}

fn layout_name(layout: Layout) -> Text {
    match layout {
        Layout::Plain => Text::LayoutPlain,
        Layout::Help => Text::LayoutHelp,
        Layout::Faq => Text::LayoutFaq,
    }
}

fn page_id_from(text: &str) -> Option<PageId> {
    text.parse::<i64>().ok().map(PageId::new)
}

fn editor_url(id: PageId, notice: &str) -> String {
    format!("{}?id={}&notice={notice}", ADMIN_PAGE, id.get())
}

fn gone() -> Response {
    redirect("/admin/pages?notice=gone")
}

// ----- the list ------------------------------------------------------------------

/// The start of the "New page" form's value for a plugin's template:
/// `plugin:<plugin>/<template>`.
const PLUGIN_TEMPLATE: &str = "plugin:";

/// `GET /admin/pages`.
pub async fn list(who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("deleted") => Some((NoticeKind::Done, Text::PageDeletedNotice)),
        Some("gone") => Some((NoticeKind::Important, Text::PageGoneNotice)),
        Some("not_found_saved") => Some((NoticeKind::Done, Text::NotFoundPageSavedNotice)),
        _ => None,
    };
    render_list(&who, &context, message, &[]).await
}

/// `POST /admin/settings/not-found`: chooses this site's page shown for
/// addresses Bottleship has no page for (each site its own, #182). Only a
/// page open to everyone is taken.
pub async fn save_not_found(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let chosen = answer(&answers, "not_found_page");
    let page = if chosen.is_empty() {
        None
    } else if let Ok(id) = chosen.parse::<i64>() {
        Some(id)
    } else {
        return redirect(ADMIN_PAGES);
    };
    match context
        .state
        .auth
        .set_not_found_page(&who, page, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => redirect("/admin/pages?notice=not_found_saved#not-found-heading"),
        Ok(false) => {
            let problems = [Problem {
                field: "not_found_page",
                text: Text::NotFoundPageNotOpen,
            }];
            render_list(&who, &context, None, &problems).await
        }
    }
}

async fn render_list(
    who: &AdminSession,
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
) -> Response {
    let pages = match context.pages().list(who).await {
        Err(error) => return server_error(error),
        Ok(pages) => pages,
    };
    let from_plugins = match context.state.auth.plugin_templates().await {
        Err(error) => return server_error(error),
        Ok(templates) => templates,
    };
    let not_found_page = match context.state.auth.not_found_page().await {
        Err(error) => return server_error(error),
        Ok(chosen) => chosen,
    };
    // Pages open to everyone, that could be the "page not found" page.
    let open_pages: Vec<(i64, &str)> = pages
        .iter()
        .filter(|page| page.access.is_public() && !page.draft)
        .map(|page| (page.id.get(), page.title.as_str()))
        .collect();
    // The Welcome template's "About your site" starts with the site's
    // description (Branding).
    let site_description = match context.state.auth.site_settings().await {
        Err(error) => return server_error(error),
        Ok(settings) => settings.description,
    };
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::AdminPagesTitle), crate::web::ui::PageHead::lead(ui.t(Text::AdminPagesIntro)).more(ui.t(Text::AdminPagesIntroMore)).id("pages-heading")))
        (super::admin_subdomains::pages_tabs(&ui, ADMIN_PAGES))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if !pages.is_empty() {
            (table_box("pages-heading", html! {
                table.users.ordered {
                    thead {
                        tr {
                            (row_order::heading(&ui))
                            th scope="col" { (ui.t(Text::ColumnTitle)) }
                            th scope="col" { (ui.t(Text::ColumnLayout)) }
                            th scope="col" { (ui.t(Text::ColumnWhoCanSee)) }
                            th scope="col" { span.visually-hidden { (ui.t(Text::ColumnActions)) } }
                        }
                    }
                    tbody {
                        @for (index, entry) in pages.iter().enumerate() {
                            (page_row(&ui, entry, index == 0, index + 1 == pages.len()))
                        }
                    }
                }
            }))
            (row_order::script(&ui))
        } @else {
            (crate::web::ui::empty_state(&ui, Text::AdminPagesNone, Text::AdminPagesNoneHow, Some("#new-page")))
        }
        (crate::web::ui::section(&ui, "new-page", Text::NewPageHeading, None, html! {
        form method="post" action=(ADMIN_PAGES) novalidate {
            fieldset.field {
                legend.label { (ui.t(Text::TemplateLegend)) }
                div.choices {
                    @for template in Template::ALL {
                        @let id = format!("template-{}", template.key());
                        div.choice {
                            input type="radio" id=(id) name="template" value=(template.key())
                                checked[template == Template::Help];
                            label for=(id) {
                                (ui.t(template.name()))
                                @if let Some(hint) = template.hint() {
                                    br; small { (ui.t(hint)) }
                                }
                            }
                        }
                    }
                }
                @if !from_plugins.is_empty() {
                    p.hint { (ui.t(Text::TemplatesFromPlugins)) }
                    div.choices {
                        @for template in &from_plugins {
                            @let value = [PLUGIN_TEMPLATE, template.plugin.as_str(), "/", template.key.as_str()].concat();
                            @let id = format!("template-plugin-{}-{}", template.plugin, template.key);
                            div.choice {
                                input type="radio" id=(id) name="template" value=(value);
                                label for=(id) {
                                    (template.name)
                                    @if !template.description.is_empty() {
                                        br; small { (template.description) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div.field {
                label.label for="title" { (ui.t(Text::PageTitleLabel)) }
                p.hint #title-hint { (ui.t(Text::NewPageTitleHint)) }
                input.text-input #title type="text" name="title" aria-describedby="title-hint" autocomplete="off";
            }
            div.field.welcome-only {
                label.label for="about" { (ui.t(Text::WelcomeAboutLabel)) }
                p.hint #about-hint { (ui.t(Text::WelcomeAboutHint)) }
                textarea.text-input #about name="about" rows="3" aria-describedby="about-hint" { (site_description) }
            }
            (submit_button(&ui, Text::AddPageButton))
        }
        }))

        (crate::web::ui::section(&ui, "not-found-heading", Text::NotFoundPageHeading, Some(html! { (ui.t(Text::NotFoundPageIntro)) }), html! {
        form method="post" action=(ADMIN_SETTINGS_NOT_FOUND) novalidate {
            div.field.field-has-problem[problem_for(problems, "not_found_page").is_some()] {
                label.label for="not_found_page" { (ui.t(Text::NotFoundPageLabel)) }
                @if let Some(problem) = problem_for(problems, "not_found_page") {
                    (one_field_problem(&ui, Some("not_found_page-problem"), problem))
                }
                select.text-input #not_found_page name="not_found_page" {
                    option value="" selected[not_found_page.is_none()] { (ui.t(Text::NotFoundPageDefault)) }
                    @for (id, title) in &open_pages {
                        option value=(id) selected[not_found_page == Some(*id)] { (title) }
                    }
                }
            }
            (submit_button(&ui, Text::NotFoundPageSaveButton))
        }
        }))
    };
    page(&ui, Text::AdminPagesTitle, !problems.is_empty(), main)
}

fn page_row(ui: &Ui, entry: &PageInfo, first: bool, last: bool) -> Markup {
    let id = entry.id.get().to_string();
    // Only the layout's name here: what it does is said where it is chosen.
    let layout = ui.t(layout_name(entry.layout));
    let layout = layout.split(':').next().unwrap_or_default();
    html! {
        tr {
            (row_order::cell(ui, &row_order::Place {
                action: ADMIN_PAGE_MOVE,
                id: &id,
                also: None,
                name: &entry.title,
                first,
                last,
            }))
            th.cell-wrap scope="row" {
                a href=(page_url(&entry.slug)) { (entry.title) } (' ')
                small { (page_url(&entry.slug)) }
                @if entry.draft { (' ') small { (ui.t(Text::DraftBadge)) } }
            }
            td { (layout) }
            td { (ui.t(access_short(&entry.access))) }
            td.users-actions {
                a.button.button-secondary href=(format!("{}?id={id}", ADMIN_PAGE)) {
                    (ui.t(Text::EditRowLink))
                    (screen_reader_context(ui, Text::ForName, &entry.title))
                }
                (' ')
                a.button.button-secondary href=(format!("{}?id={id}", ADMIN_PAGE_DELETE)) {
                    (ui.t(Text::DeletePageLink))
                    (screen_reader_context(ui, Text::ForName, &entry.title))
                }
            }
        }
    }
}

/// `POST /admin/pages`: makes a page from a template, for admins only
/// until the admin says otherwise, and opens it for filling in.
pub async fn create(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let ui = Ui::current();
    let chosen = answer(&answers, "template");
    // A plugin's template: its text and pictures are copied in, and from
    // then on the page is the owner's (switching the plugin off or removing
    // it leaves the page as it is).
    let from_plugin = match chosen
        .strip_prefix(PLUGIN_TEMPLATE)
        .and_then(|rest| rest.split_once('/'))
    {
        None => None,
        Some((plugin, key)) => match context.state.auth.plugin_template(plugin, key).await {
            Err(error) => return server_error(error),
            Ok(found) => found,
        },
    };
    let template = Template::from_key(chosen).unwrap_or(Template::Blank);
    let activity_days = match context.state.auth.site_settings().await {
        Err(error) => return server_error(error),
        Ok(settings) => settings.activity_days,
    };
    let (layout, default_title, body) = template.starts_as(activity_days);
    let body = match &from_plugin {
        // A plugin never places uptime: its status lines are removed.
        Some(content) => crate::content::body::without_status_lines(&content.body),
        None => body.map(|text| ui.t(text).into_owned()).unwrap_or_default(),
    };
    let layout = if from_plugin.is_some() {
        Layout::Plain
    } else {
        layout
    };
    let typed = answer(&answers, "title").trim();
    let title = if !typed.is_empty() {
        typed.to_string()
    } else if let Some(content) = &from_plugin {
        content.name.clone()
    } else {
        ui.t(default_title).into_owned()
    };
    let pages = context.pages();
    // A second Help page becomes /p/help-2, and so on.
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
            body: body.clone(),
            layout,
            draft: false,
            // The Home templates hold only what is already public: open to
            // everyone, so the page can be chosen for visitors at once.
            access: if template.is_html() && from_plugin.is_none() {
                Access::Everyone
            } else {
                Access::Admins
            },
            description: String::new(),
        };
        match pages.create(&who, form, false, context.from, now()).await {
            Err(error) => return server_error(error),
            Ok(SaveOutcome::Saved(id)) if template.is_html() && from_plugin.is_none() => {
                let html = match template {
                    Template::SignIn => {
                        crate::home::templates::sign_in(&ui.site_name, ui.language.code())
                    }
                    _ => match welcome_html(&context, &ui, answer(&answers, "about"), id).await {
                        Err(error) => return server_error(error),
                        Ok(html) => html,
                    },
                };
                return match super::admin_page_html::start_with_html(
                    &who, &context, id, &title, html,
                )
                .await
                {
                    Err(error) => server_error(error),
                    Ok(true) => redirect(&editor_url(id, "made")),
                    Ok(false) => {
                        let problems = [Problem {
                            field: "title",
                            text: Text::PageNotMade,
                        }];
                        render_list(&who, &context, None, &problems).await
                    }
                };
            }
            Ok(SaveOutcome::Saved(id)) => {
                for (name, _, data) in from_plugin
                    .map(|content| content.pictures)
                    .unwrap_or_default()
                {
                    // Each picture was checked when the plugin was installed
                    // (kind, size, name, at most MAX_PICTURES), so a refusal
                    // here means something changed underneath: say so.
                    match pages.add_picture(&who, id, &name, data, now()).await {
                        Err(error) => return server_error(error),
                        Ok(Ok(_)) => {}
                        Ok(Err(_)) => return server_error(crate::auth::AuthError::Interrupted),
                    }
                }
                return redirect(&editor_url(id, "made"));
            }
            Ok(SaveOutcome::SlugTaken) => continue,
            Ok(SaveOutcome::Refused(refused)) => {
                return render_list(&who, &context, None, &problems_for(&refused)).await;
            }
            Ok(SaveOutcome::Gone) => return gone(),
        }
    }
    let problems = [Problem {
        field: "title",
        text: Text::SlugTaken,
    }];
    render_list(&who, &context, None, &problems).await
}

/// A ready-made page the Landing page screen makes in one click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadyPage {
    /// The sign-in box over pictures.
    SignIn,
    /// General information, with a Sign in button.
    Information,
}

/// Makes one of the Home templates, open to everyone, with its HTML in place,
/// and says which page it is. `None`: it couldn't be made.
pub(super) async fn make_ready_page(
    who: &AdminSession,
    context: &Context,
    ready: ReadyPage,
) -> Result<Option<PageId>, crate::auth::AuthError> {
    let ui = Ui::current();
    let template = match ready {
        ReadyPage::SignIn => Template::SignIn,
        ReadyPage::Information => Template::Welcome,
    };
    let (layout, title, _) = template.starts_as(0);
    let title = ui.t(title).into_owned();
    let pages = context.pages();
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
            layout,
            draft: false,
            access: Access::Everyone,
            description: String::new(),
        };
        match pages.create(who, form, false, context.from, now()).await? {
            SaveOutcome::Saved(id) => {
                let html = match ready {
                    ReadyPage::SignIn => {
                        crate::home::templates::sign_in(&ui.site_name, ui.language.code())
                    }
                    ReadyPage::Information => welcome_html(context, &ui, "", id).await?,
                };
                let made =
                    super::admin_page_html::start_with_html(who, context, id, &title, html).await?;
                return Ok(made.then_some(id));
            }
            SaveOutcome::SlugTaken => {}
            SaveOutcome::Refused(_) | SaveOutcome::Gone => return Ok(None),
        }
    }
    Ok(None)
}

/// The Welcome template's HTML (#461): the site's name, what the admin wrote
/// about it, the sign-in message, a Sign in button and the pages open to
/// everyone, as they are now. `own` is the page being made, which doesn't
/// list itself.
async fn welcome_html(
    context: &Context,
    ui: &Ui,
    about: &str,
    own: PageId,
) -> Result<String, crate::auth::AuthError> {
    let message = context.state.auth.sign_in_message().await?;
    let open: Vec<crate::home::templates::Open> = context
        .state
        .pages()
        .menu(&crate::access::Viewer::Anonymous)
        .await?
        .into_iter()
        .filter(|page| page.id != own && page.in_menu())
        .map(|page| crate::home::templates::Open {
            address: super::site_pages::page_url(&page.slug),
            name: page.title,
        })
        .collect();
    let sign_in = ui.t(Text::SignInButton);
    let open_heading = ui.t(Text::SignInPagesHeading);
    let ask = ui.t(Text::HaveInviteCodeLink);
    let write_here = ui.t(Text::WelcomeWriteHere);
    Ok(crate::home::templates::welcome(
        &crate::home::templates::Welcome {
            site: &ui.site_name,
            lang: ui.language.code(),
            description: about,
            message: &message,
            open: &open,
            ask: Some(super::common::JOIN),
            words: crate::home::templates::WelcomeWords {
                sign_in: &sign_in,
                open_heading: &open_heading,
                ask: &ask,
                write_here: &write_here,
            },
        },
    ))
}

/// `POST /admin/pages/move`.
pub async fn move_page(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = page_id_from(answer(&answers, "id")) else {
        return gone();
    };
    let Some(step) = row_order::step(&answers) else {
        return redirect(ADMIN_PAGES);
    };
    match context.pages().move_page(&who, id, step).await {
        Err(error) => server_error(error),
        Ok(true) => row_order::saved(&answers, ADMIN_PAGES),
        Ok(false) => gone(),
    }
}

/// `GET /admin/pages/delete?id=3`: asks first.
pub async fn confirm_delete(who: AdminSession, context: Context) -> Response {
    let Some(id) = context.query.get("id").and_then(page_id_from) else {
        return gone();
    };
    let found = match context.pages().get(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return gone(),
        Ok(Some(found)) => found,
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::DeletePageTitle)) }
        p { strong { (found.title) } }
        p { (ui.t(Text::DeletePageBody)) }
        (button_with_value(&ui, ADMIN_PAGE_DELETE, "id", &id.get().to_string(), Text::ConfirmDeletePageButton, None))
        p { a href=(ADMIN_PAGES) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::DeletePageTitle, false, main)
}

/// `POST /admin/pages/delete`.
pub async fn delete(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = page_id_from(answer(&answers, "id")) else {
        return gone();
    };
    match context.pages().delete(&who, id, context.from, now()).await {
        Err(error) => server_error(error),
        Ok(true) => {
            // Its HTML's files, if it had any, are now used by nothing.
            if let Err(error) = context.sites().forget_unused_contents().await {
                return server_error(error);
            }
            redirect("/admin/pages?notice=deleted")
        }
        Ok(false) => gone(),
    }
}

// ----- filling a page in --------------------------------------------------------------

/// `GET /admin/page?id=3`.
pub async fn edit(who: AdminSession, context: Context) -> Response {
    let Some(id) = context.query.get("id").and_then(page_id_from) else {
        return gone();
    };
    let found = match context.pages().get(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return gone(),
        Ok(Some(found)) => found,
    };
    let message = match context.query.get("notice") {
        Some("made") => Some((NoticeKind::Done, Text::PageMadeNotice)),
        Some("saved") => Some((NoticeKind::Done, Text::PageSavedNotice)),
        Some("picture_added") => Some((NoticeKind::Done, Text::PictureAddedNotice)),
        Some("picture_removed") => Some((NoticeKind::Done, Text::PictureRemovedNotice)),
        Some("html_saved") => Some((NoticeKind::Done, Text::PageHtmlSavedNotice)),
        Some("html_switched") => Some((NoticeKind::Done, Text::PageHtmlSwitchedNotice)),
        _ => None,
    };
    let form = PageForm {
        title: found.title.clone(),
        slug: found.slug.clone(),
        body: found.body.clone(),
        layout: found.layout,
        draft: found.draft,
        access: found.access.clone(),
        description: found.description.clone(),
    };
    render_editor(&who, &context, id, &form, message, &[]).await
}

/// The editor for a saved page as it is stored, with a message or problems
/// (the HTML part's answers, #464).
pub(crate) async fn render_saved(
    who: &AdminSession,
    context: &Context,
    id: PageId,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
) -> Response {
    let found = match context.pages().get(who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return gone(),
        Ok(Some(found)) => found,
    };
    let form = PageForm {
        title: found.title.clone(),
        slug: found.slug.clone(),
        body: found.body.clone(),
        layout: found.layout,
        draft: found.draft,
        access: found.access.clone(),
        description: found.description.clone(),
    };
    render_editor(who, context, id, &form, message, problems).await
}

async fn render_editor(
    who: &AdminSession,
    context: &Context,
    id: PageId,
    form: &PageForm,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
) -> Response {
    let (pictures, groups) = match (
        context.pages().pictures(who, id).await,
        context.state.auth.groups(who).await,
    ) {
        (Err(error), _) | (_, Err(error)) => return server_error(error),
        (Ok(pictures), Ok(groups)) => (pictures, groups),
    };
    let (stored, html) = match (
        context.pages().get(who, id).await,
        context.sites().page_html_info(who, id.get()).await,
    ) {
        (Err(error), _) | (_, Err(error)) => return server_error(error),
        (Ok(None), _) => return gone(),
        (Ok(Some(stored)), Ok(html)) => (stored, html),
    };
    // Files from other sites (#464), once it has HTML.
    let theme_css = crate::web::theme::page_theme_css(context).await;
    let address = [crate::web::pages::common::PAGE_PREFIX, stored.slug.as_str()].concat();
    let make_prompt = crate::sites::ai_help::make_prompt(&crate::sites::ai_help::MakeDetails {
        title: &stored.title,
        description: &stored.description,
        address: &address,
        theme_css: &theme_css,
    });
    let outside = if html.live.is_some() {
        match super::outside_panel::for_place(context, crate::sites::allowed::Place::Page(id.get()))
            .await
        {
            Err(error) => return server_error(error),
            Ok(panel) => Some(panel),
        }
    } else {
        None
    };
    let missing: Vec<String> = crate::content::body::pictures(&form.body)
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| !pictures.iter().any(|picture| &picture.name == name))
        .collect();
    let ui = Ui::current();
    let two_step = matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)));
    let main = html! {
        p { a href=(ADMIN_PAGES) { (ui.t(Text::AdminPagesTitle)) } }
        (problem_list(&ui, problems))
        h1 { (ui.t(Text::EditPageTitle)) }
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @for name in &missing {
            (notice(&ui, NoticeKind::Important, Text::PictureNotUploaded))
            p { code { (name) } }
        }
        p { a href=(page_url(&form.slug)) { (ui.t(Text::OpenPageLink)) } }
        @if problems.iter().any(|problem| matches!(problem.text, Text::PageStatusNeedsTwoStep | Text::PageStatusWideningNeedsTwoStep)) {
            p { a href=(crate::web::pages::common::ACCOUNT) { (ui.t(Text::SetUpTwoFactorLink)) } }
        }
        (editor_form(&ui, id, form, &groups, problems, two_step))
        h2 #pictures-heading { (ui.t(Text::PicturesHeading)) }
        (pictures_table(&ui, id, &pictures))
        (super::admin_page_html::section(&ui, &stored, &html, problems, &make_prompt))
        @if let Some(outside) = outside {
            (outside)
        }
    };
    page(&ui, Text::EditPageTitle, !problems.is_empty(), main)
}

fn field_problem(ui: &Ui, problems: &[Problem], field: &str) -> Markup {
    html! {
        @for problem in problems.iter().filter(|problem| problem.field == field) {
            (crate::web::ui::field_problem(ui, None, problem.text))
        }
    }
}

fn editor_form(
    ui: &Ui,
    id: PageId,
    form: &PageForm,
    groups: &[GroupInfo],
    problems: &[Problem],
    two_step: bool,
) -> Markup {
    html! {
        form method="post" action=(ADMIN_PAGE) enctype="multipart/form-data" novalidate {
            (hidden_field("id", &id.get().to_string()))
            div.field {
                label.label for="title" { (ui.t(Text::PageTitleLabel)) }
                (field_problem(ui, problems, "title"))
                input.text-input #title type="text" name="title" value=(form.title);
            }
            div.field {
                label.label for="slug" { (ui.t(Text::PageAddressLabel)) }
                p.hint #slug-hint { (ui.t(Text::PageAddressHint { max: MAX_SLUG_CHARS })) }
                (field_problem(ui, problems, "slug"))
                input.text-input #slug type="text" name="slug" value=(form.slug)
                    aria-describedby="slug-hint" autocomplete="off" spellcheck="false";
            }
            fieldset.field {
                legend.label { (ui.t(Text::LayoutLegend)) }
                div.choices {
                    @for layout in Layout::ALL {
                        @let choice_id = format!("layout-{}", layout.key());
                        div.choice {
                            input type="radio" id=(choice_id) name="layout" value=(layout.key())
                                checked[layout == form.layout];
                            label for=(choice_id) { (ui.t(layout_name(layout))) }
                        }
                    }
                }
            }
            div.field {
                label.label for="description" { (ui.t(Text::PageDescriptionLabel)) }
                p.hint #description-hint { (ui.t(Text::PageDescriptionHint { max: MAX_DESCRIPTION_CHARS })) }
                (field_problem(ui, problems, "description"))
                input.text-input #description type="text" name="description" value=(form.description)
                    aria-describedby="description-hint" autocomplete="off";
            }
            div.field {
                label.label for="body" { (ui.t(Text::PageTextLabel)) }
                div.hint #body-hint {
                    p { (ui.t(Text::PageTextHint)) }
                    ul.marks {
                        li { code { (HEADING_MARK) } (ui.t(Text::MarkHeading)) }
                        li { code { (SMALL_HEADING_MARK) } (ui.t(Text::MarkSmallHeading)) }
                        li { code { (LIST_MARK) } (ui.t(Text::MarkList)) }
                        li { code { "[" (ui.t(Text::MarkWords)) "](https://…)" } (ui.t(Text::MarkLink)) }
                        li { code { "![" (ui.t(Text::MarkDescription)) "](picture.jpg)" } (ui.t(Text::MarkPicture)) }
                        @if two_step {
                            li { code { (crate::content::body::STATUS_MARK_EXAMPLE) } (ui.t(Text::MarkStatus)) }
                        }
                        li { code { (crate::content::body::OUTSIDE_SERVICES_MARK) } (ui.t(Text::MarkOutsideServices)) }
                        @if ui.shell.features.contact {
                            li { code { (crate::content::body::CONTACT_FORM_MARK) } (crate::web::ui::linked(ui, Text::MarkContactForm, crate::web::pages::common::ADMIN_MESSAGES)) }
                        }
                    }
                    p { (ui.t(Text::PageTextLayoutHint)) }
                }
                (field_problem(ui, problems, "body"))
                textarea.text-input.page-text #body name="body" rows="18" aria-describedby="body-hint"
                    maxlength=(MAX_BODY_BYTES) { (form.body) }
            }
            div.field {
                (access_select(ui, "access", None, html! { (ui.t(Text::PageAccessLegend)) }, &DASHBOARD_ACCESS, access_word(&form.access)))
            }
            (group_boxes("page", None, html! { (ui.t(Text::GroupsLegend)) }, groups, &groups_of(&form.access)))
            div.field {
                div.choice {
                    input #draft type="checkbox" name="draft" value="1" checked[form.draft];
                    label for="draft" { (ui.t(Text::DraftLabel)) }
                }
            }
            div.field {
                label.label for="picture" { (ui.t(Text::AddPictureLabel)) }
                p.hint #picture-hint { (ui.t(Text::AddPictureHint { mb: MAX_PICTURE_BYTES / (1024 * 1024) })) }
                (field_problem(ui, problems, "picture"))
                input.file-input #picture type="file" name="picture"
                    accept=".png,.jpg,.jpeg,.gif,.webp,image/png,image/jpeg,image/gif,image/webp"
                    aria-describedby="picture-hint";
            }
            (submit_button(ui, Text::SavePageButton))
        }
    }
}

fn pictures_table(ui: &Ui, id: PageId, pictures: &[PictureInfo]) -> Markup {
    html! {
        @if pictures.is_empty() {
            p { (ui.t(Text::NoPicturesYet)) }
        } @else {
            (table_box("pictures-heading", html! {
                table {
                    thead {
                        tr {
                            th scope="col" { (ui.t(Text::ColumnName)) }
                            th scope="col" { (ui.t(Text::ColumnSize)) }
                            th scope="col" { (ui.t(Text::ColumnWriteInText)) }
                            th scope="col" { (ui.t(Text::ColumnActions)) }
                        }
                    }
                    tbody {
                        @for picture in pictures {
                            tr {
                                th scope="row" { (picture.name) }
                                td { (ui.t(Text::Kilobytes { kilobytes: picture.bytes.div_ceil(1024) })) }
                                td { code { "![" (ui.t(Text::MarkDescription)) "](" (picture.name) ")" } }
                                td {
                                    form method="post" action=(ADMIN_PAGE_PICTURE_DELETE) {
                                        (hidden_field("id", &id.get().to_string()))
                                        (hidden_field("name", &picture.name))
                                        (secondary_button(ui, Text::RemovePictureButton, Some((Text::ForName, &picture.name))))
                                    }
                                }
                            }
                        }
                    }
                }
            }))
        }
    }
}

fn problems_for(refused: &[PageRefused]) -> Vec<Problem> {
    refused
        .iter()
        .map(|refused| match refused {
            PageRefused::TitleMissing => Problem {
                field: "title",
                text: Text::PageTitleMissing,
            },
            PageRefused::TitleTooLong => Problem {
                field: "title",
                text: Text::PageTitleTooLong {
                    max: MAX_TITLE_CHARS,
                },
            },
            PageRefused::SlugMissing => Problem {
                field: "slug",
                text: Text::SlugMissing,
            },
            PageRefused::SlugTooLong => Problem {
                field: "slug",
                text: Text::SlugTooLong {
                    max: MAX_SLUG_CHARS,
                },
            },
            PageRefused::SlugBadCharacters => Problem {
                field: "slug",
                text: Text::SlugBadCharacters,
            },
            PageRefused::DescriptionTooLong => Problem {
                field: "description",
                text: Text::PageDescriptionTooLong {
                    max: MAX_DESCRIPTION_CHARS,
                },
            },
            PageRefused::BodyTooLong => Problem {
                field: "body",
                text: Text::PageTextTooLong,
            },
            PageRefused::StatusNeedsTwoStep => Problem {
                field: "body",
                text: Text::PageStatusNeedsTwoStep,
            },
            PageRefused::StatusWideningNeedsTwoStep => Problem {
                field: "body",
                text: Text::PageStatusWideningNeedsTwoStep,
            },
            PageRefused::PictureNeedsDescription => Problem {
                field: "body",
                text: Text::PictureNeedsDescription,
            },
        })
        .collect()
}

fn form_from(answers: &FormAnswers) -> PageForm {
    PageForm {
        title: answer(answers, "title").to_string(),
        slug: answer(answers, "slug").to_string(),
        body: answer(answers, "body").replace("\r\n", "\n"),
        layout: Layout::from_key(answer(answers, "layout")).unwrap_or_default(),
        draft: answer(answers, "draft") == "1",
        access: access_from(answer(answers, "access"), answers),
        description: answer(answers, "description").to_string(),
    }
}

/// `POST /admin/page`: saves the page and, if one was chosen, adds a
/// picture. A sign that the form arrived cut short (too big) changes
/// nothing.
pub async fn save(who: AdminSession, uploaded: Uploaded) -> Response {
    let Uploaded {
        context,
        answers,
        file,
        too_big,
    } = uploaded;
    let Some(id) = page_id_from(answer(&answers, "id")) else {
        return gone();
    };
    let form = form_from(&answers);
    if too_big {
        let problems = [Problem {
            field: "picture",
            text: Text::PictureTooBig {
                mb: MAX_PICTURE_BYTES / (1024 * 1024),
            },
        }];
        return render_editor(&who, &context, id, &form, None, &problems).await;
    }
    let pages = context.pages();
    let two_step = matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)));
    match pages
        .update(&who, id, form.clone(), two_step, context.from, now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(SaveOutcome::Gone) => return gone(),
        Ok(SaveOutcome::SlugTaken) => {
            let problems = [Problem {
                field: "slug",
                text: Text::SlugTaken,
            }];
            return render_editor(&who, &context, id, &form, None, &problems).await;
        }
        Ok(SaveOutcome::Refused(refused)) => {
            return render_editor(&who, &context, id, &form, None, &problems_for(&refused)).await;
        }
        Ok(SaveOutcome::Saved(_)) => {}
    }
    let Some(file) = file else {
        return redirect(&editor_url(id, "saved"));
    };
    let problem = match pages
        .add_picture(&who, id, &file.file_name, file.bytes, now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(Ok(Some(_))) => return redirect(&editor_url(id, "picture_added")),
        Ok(Ok(None)) => return gone(),
        Ok(Err(PictureRefused::TooBig)) => Text::PictureTooBig {
            mb: MAX_PICTURE_BYTES / (1024 * 1024),
        },
        Ok(Err(PictureRefused::NotAPicture)) => Text::PictureWrongKind,
        Ok(Err(PictureRefused::TooMany)) => Text::TooManyPictures,
    };
    let problems = [Problem {
        field: "picture",
        text: problem,
    }];
    let message = Some((NoticeKind::Done, Text::PageSavedNotice));
    render_editor(&who, &context, id, &form, message, &problems).await
}

/// `POST /admin/page/picture/delete`.
pub async fn delete_picture(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = page_id_from(answer(&answers, "id")) else {
        return gone();
    };
    match context
        .pages()
        .delete_picture(&who, id, answer(&answers, "name"))
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => redirect(&editor_url(id, "picture_removed")),
    }
}
