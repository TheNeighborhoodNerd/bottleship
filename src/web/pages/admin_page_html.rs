//! The "Your own HTML" part of a page's editor (#464, 2026-12-03: every
//! page can be HTML): what the page shows, pasting or uploading its HTML,
//! and its kept versions. The HTML is kept by `crate::sites::pages` and
//! served by `crate::web::page_files`.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::content::{PageId, PageInfo};
use crate::sites::pages::{PageHtmlInfo, PageUploadOutcome};
use crate::sites::{KEEP_VERSIONS, Upload, VersionId, VersionInfo};
use crate::web::clock::Moment;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_sites::upload_problem;
use crate::web::pages::common::{
    ADMIN_LANDING_AI_RULES, ADMIN_PAGE, ADMIN_PAGE_HTML, ADMIN_PAGE_HTML_DOWNLOAD,
    ADMIN_PAGE_HTML_VERSION, answer, redirect, server_error,
};
use crate::web::request::{MAX_PASTED_HTML_BYTES, PASTED_HTML_FIELD};
use crate::web::text::Text;
use crate::web::ui::{
    FileField, Problem, Ui, file_field, hidden_field, secondary_button, submit_button,
};
use crate::web::{Context, Posted, UploadedSite, now};

/// What a page shows: its text, or its HTML in the menu or full screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shows {
    Text,
    Framed,
    Full,
}

impl Shows {
    const ALL: [Self; 3] = [Self::Text, Self::Framed, Self::Full];

    fn of(page: &PageInfo) -> Self {
        match (page.html, page.framed) {
            (false, _) => Self::Text,
            (true, true) => Self::Framed,
            (true, false) => Self::Full,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Framed => "framed",
            Self::Full => "full",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shows| shows.key() == key)
    }

    fn name(self) -> Text {
        match self {
            Self::Text => Text::PageHtmlShowsText,
            Self::Framed => Text::PageHtmlShowsFramed,
            Self::Full => Text::PageHtmlShowsFull,
        }
    }

    /// `(html, framed)`, as the page keeps them.
    fn switches(self) -> (bool, bool) {
        match self {
            Self::Text => (false, true),
            Self::Framed => (true, true),
            Self::Full => (true, false),
        }
    }
}

fn editor_url(id: PageId, notice: &str) -> String {
    [
        ADMIN_PAGE,
        "?id=",
        &id.get().to_string(),
        "&notice=",
        notice,
        "#page-html",
    ]
    .concat()
}

/// The section, under the page's own form.
pub fn section(
    ui: &Ui,
    page: &PageInfo,
    info: &PageHtmlInfo,
    problems: &[Problem],
    make_prompt: &str,
) -> Markup {
    let shows = Shows::of(page);
    let problem = |field: &str| {
        html! {
            @for problem in problems.iter().filter(|problem| problem.field == field) {
                (crate::web::ui::field_problem(ui, None, problem.text))
            }
        }
    };
    html! {
        h2 #page-html { (ui.t(Text::PageHtmlHeading)) }
        p { (ui.t(Text::PageHtmlIntro)) }
        (ai_prompt_with(ui, "ai-make", Text::AiMakeSummary, Text::AiMakeHint, make_prompt, html! {
            p { a.button.button-secondary href=(ADMIN_LANDING_AI_RULES) download { (ui.t(Text::LandingAiDownload)) } }
        }))
        form method="post" action=(ADMIN_PAGE_HTML) enctype="multipart/form-data" novalidate {
            (hidden_field("id", &page.id.get().to_string()))
            fieldset.field {
                legend.label { (ui.t(Text::PageHtmlShowsLegend)) }
                (problem("shows"))
                div.choices {
                    @for choice in Shows::ALL {
                        @let choice_id = format!("shows-{}", choice.key());
                        div.choice {
                            input type="radio" id=(choice_id) name="shows" value=(choice.key())
                                checked[choice == shows];
                            label for=(choice_id) { (ui.t(choice.name())) }
                        }
                    }
                }
            }
            div.field {
                label.label for="html" { (ui.t(Text::PageHtmlPasteLabel)) }
                p.hint #html-hint { (ui.t(Text::PageHtmlPasteHint { kb: MAX_PASTED_HTML_BYTES / 1024 })) }
                (problem(PASTED_HTML_FIELD))
                textarea.text-input.page-text #html name=(PASTED_HTML_FIELD) rows="10"
                    aria-describedby="html-hint" spellcheck="false" autocomplete="off" {}
            }
            (file_field(ui, &FileField {
                name: "html_file",
                label: Text::PageHtmlFileLabel,
                hint: Some(Text::PageHtmlFileHint { keep: KEEP_VERSIONS }),
                problem: problems
                    .iter()
                    .find(|problem| problem.field == "html_file")
                    .map(|problem| problem.text),
                accept: ".zip,.html,.htm",
            }))
            (submit_button(ui, Text::PageHtmlSaveButton))
        }
        h3 #page-html-versions { (ui.t(Text::PageHtmlVersionsHeading)) }
        @if info.versions.is_empty() {
            (crate::web::ui::empty_state(ui, Text::PageHtmlNoneYet, Text::PageHtmlNoneYetHow, None))
        } @else {
            (table_box("page-html-versions", html! {
                table {
                    thead {
                        tr {
                            th scope="col" { (ui.t(Text::ColumnVersion)) }
                            th scope="col" { (ui.t(Text::ColumnStatus)) }
                            th scope="col" { (ui.t(Text::ColumnUploaded)) }
                            th scope="col" { (ui.t(Text::ColumnBy)) }
                            th scope="col" { (ui.t(Text::ColumnFile)) }
                            th scope="col" { (ui.t(Text::ColumnFiles)) }
                            th scope="col" { (ui.t(Text::ColumnSize)) }
                            th scope="col" { (ui.t(Text::ColumnDownload)) }
                        }
                    }
                    tbody {
                        @for version in &info.versions {
                            (version_row(ui, page.id, info, version))
                        }
                    }
                }
            }))
        }
    }
}

fn version_row(ui: &Ui, id: PageId, info: &PageHtmlInfo, version: &VersionInfo) -> Markup {
    let when = Moment::in_zone(version.uploaded_at, &ui.time_zone);
    let number = version.number.to_string();
    html! {
        tr {
            th scope="row" { (ui.t(Text::VersionNumber { number: version.number })) }
            td {
                @if info.live == Some(version.id) {
                    strong { (ui.t(Text::VersionLive)) }
                } @else {
                    form method="post" action=(ADMIN_PAGE_HTML_VERSION) {
                        (hidden_field("id", &id.get().to_string()))
                        (hidden_field("version", &version.id.get().to_string()))
                        (secondary_button(ui, Text::UseVersionButton, Some((Text::UseVersionContext, &number))))
                    }
                }
            }
            td { time datetime=(when.machine) { (when.shown) } }
            td {
                @match &version.uploaded_by {
                    Some(name) => (name),
                    None => (ui.t(Text::NobodyNamed)),
                }
            }
            td { (version.file_name) }
            td { (version.file_count) }
            td { (ui.t(Text::FileSize { bytes: version.total_bytes })) }
            td {
                a href=(download_url(id, version.id)) download {
                    (ui.t(Text::DownloadVersion { number: version.number }))
                }
            }
        }
    }
}

fn download_url(id: PageId, version: VersionId) -> String {
    [
        ADMIN_PAGE_HTML_DOWNLOAD,
        "?id=",
        &id.get().to_string(),
        "&version=",
        &version.get().to_string(),
    ]
    .concat()
}

/// A prompt for an AI, to copy (#464): folded away under `summary`, shown
/// as text anyone can select, with a Copy button where scripts run.
pub fn ai_prompt(ui: &Ui, id: &str, summary: Text, hint: Text, prompt: &str) -> Markup {
    ai_prompt_with(ui, id, summary, hint, prompt, html! {})
}

/// [`ai_prompt`] with more to offer inside the same box.
fn ai_prompt_with(
    ui: &Ui,
    id: &str,
    summary: Text,
    hint: Text,
    prompt: &str,
    more: Markup,
) -> Markup {
    let hint_id = [id, "-hint"].concat();
    html! {
        details.ai-prompt {
            summary { (ui.t(summary)) }
            p.hint #(hint_id) { (ui.t(hint)) }
            pre.config-text.ai-prompt-text #(id) tabindex="0" aria-describedby=(hint_id) { (prompt) }
            button.button.button-secondary type="button" data-copy=(id)
                data-copied=(ui.t(Text::CopiedNotice)) hidden { (ui.t(Text::CopyButton)) }
            (more)
        }
    }
}

/// `GET /admin/page/html/download?id=…&version=…`: one version of a page's
/// HTML as a zip, with the rules for an AI as `AGENTS.md` (#464).
pub async fn download(who: AdminSession, context: Context) -> Response {
    use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
    use axum::response::IntoResponse;
    let number = |name: &str| {
        context
            .query
            .get(name)
            .and_then(|number| number.parse::<i64>().ok())
    };
    let (Some(id), Some(version)) = (number("id"), number("version")) else {
        return redirect(crate::web::pages::common::ADMIN_PAGES);
    };
    let page = match context.pages().get(&who, PageId::new(id)).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(crate::web::pages::common::ADMIN_PAGES),
        Ok(Some(page)) => page,
    };
    let files = match context.sites().page_html_version_files(id, version).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(&editor_url(page.id, "")),
        Ok(Some(found)) => found,
    };
    let (number, files) = files;
    let zipped = tokio::task::spawn_blocking(move || {
        crate::sites::keep_local::zipped(&crate::sites::ai_help::with_rules(files))
    })
    .await;
    let Ok(Ok(bytes)) = zipped else {
        return server_error(crate::auth::AuthError::Interrupted);
    };
    let disposition = crate::sites::ai_help::download_disposition(&page.slug, number);
    (
        [
            (CONTENT_TYPE, "application/zip".to_string()),
            (CONTENT_DISPOSITION, disposition),
            (CACHE_CONTROL, "no-store".to_string()),
        ],
        bytes,
    )
        .into_response()
}

/// Writes pasted HTML to a temporary file in the store, as an upload of
/// one HTML file would arrive.
async fn pasted(context: &Context, html: String) -> Result<Upload, crate::auth::AuthError> {
    let store = crate::sites::store::FileStore::new(context.state.db.data_dir());
    let written = tokio::task::spawn_blocking(move || {
        let mut incoming = store.upload_file()?;
        std::io::Write::write_all(&mut incoming, html.as_bytes())?;
        Ok::<_, std::io::Error>(incoming)
    })
    .await;
    match written {
        Ok(Ok(incoming)) => Ok(Upload {
            file_name: "index.html".to_string(),
            file: incoming,
            folder: String::new(),
        }),
        Ok(Err(error)) => Err(crate::auth::AuthError::Files(error)),
        Err(_) => Err(crate::auth::AuthError::Interrupted),
    }
}

/// `POST /admin/page/html`: what the page shows, and new HTML (pasted or a
/// file) as its next version.
pub async fn save(who: AdminSession, uploaded: UploadedSite) -> Response {
    let UploadedSite {
        context,
        answers,
        file,
    } = uploaded;
    let Some(id) = answer(&answers, "id").parse::<i64>().ok().map(PageId::new) else {
        return redirect(crate::web::pages::common::ADMIN_PAGES);
    };
    let page = match context.pages().get(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(crate::web::pages::common::ADMIN_PAGES),
        Ok(Some(page)) => page,
    };
    let shows = Shows::from_key(answer(&answers, "shows")).unwrap_or(Shows::of(&page));
    let text = answer(&answers, PASTED_HTML_FIELD).trim().to_string();
    let upload = match file {
        Some(file) => Some((file, "html_file")),
        None if !text.is_empty() => match pasted(&context, text).await {
            Err(error) => return server_error(error),
            Ok(upload) => Some((upload, PASTED_HTML_FIELD)),
        },
        None => None,
    };
    let sites = context.sites();
    if let Some((upload, field)) = upload {
        match sites
            .upload_page_html(
                &who,
                id.get(),
                page.title.clone(),
                upload,
                context.from,
                now(),
            )
            .await
        {
            Err(error) => return server_error(error),
            Ok(PageUploadOutcome::PageGone) => {
                return redirect(crate::web::pages::common::ADMIN_PAGES);
            }
            Ok(PageUploadOutcome::Refused(refused)) => {
                let problems = [Problem {
                    field,
                    text: upload_problem(&refused),
                }];
                return super::admin_pages::render_saved(&who, &context, id, None, &problems).await;
            }
            Ok(PageUploadOutcome::Uploaded(_)) => {}
        }
    }
    if shows != Shows::Text {
        match sites.page_html_secret(id.get()).await {
            Err(error) => return server_error(error),
            Ok(None) => {
                let problems = [Problem {
                    field: "shows",
                    text: Text::PageHtmlMissing,
                }];
                return super::admin_pages::render_saved(&who, &context, id, None, &problems).await;
            }
            Ok(Some(_)) => {}
        }
    }
    let (html, framed) = shows.switches();
    match context
        .pages()
        .set_html(&who, id, html, framed, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(false) => redirect(crate::web::pages::common::ADMIN_PAGES),
        Ok(true) => redirect(&editor_url(id, "html_saved")),
    }
}

/// A new page's first version from a template's HTML (#461), shown full
/// screen. `false` when the page went meanwhile or the HTML was refused.
pub(super) async fn start_with_html(
    who: &AdminSession,
    context: &Context,
    id: PageId,
    title: &str,
    html: String,
) -> Result<bool, crate::auth::AuthError> {
    let stored = store_start(who, context, id, title, html).await;
    if !matches!(stored, Ok(true)) {
        remove_unfilled(who, context, id).await?;
    }
    stored
}

/// Takes away a page that was made for some HTML and didn't get it.
pub(super) async fn remove_unfilled(
    who: &AdminSession,
    context: &Context,
    id: PageId,
) -> Result<(), crate::auth::AuthError> {
    context.pages().delete(who, id, context.from, now()).await?;
    context.sites().forget_unused_contents().await
}

async fn store_start(
    who: &AdminSession,
    context: &Context,
    id: PageId,
    title: &str,
    html: String,
) -> Result<bool, crate::auth::AuthError> {
    let upload = pasted(context, html).await?;
    match context
        .sites()
        .upload_page_html(
            who,
            id.get(),
            title.to_string(),
            upload,
            context.from,
            now(),
        )
        .await?
    {
        PageUploadOutcome::Uploaded(_) => {}
        PageUploadOutcome::PageGone | PageUploadOutcome::Refused(_) => return Ok(false),
    }
    let (html, framed) = Shows::Full.switches();
    context
        .pages()
        .set_html(who, id, html, framed, context.from, now())
        .await
}

/// `POST /admin/page/html/version`: puts another kept version back.
pub async fn use_version(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = answer(&answers, "id").parse::<i64>().ok().map(PageId::new) else {
        return redirect(crate::web::pages::common::ADMIN_PAGES);
    };
    let Some(version) = answer(&answers, "version")
        .parse::<i64>()
        .ok()
        .map(VersionId::new)
    else {
        return redirect(&editor_url(id, ""));
    };
    let page = match context.pages().get(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(crate::web::pages::common::ADMIN_PAGES),
        Ok(Some(page)) => page,
    };
    match context
        .sites()
        .use_page_html_version(&who, id.get(), page.title, version, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(false) => redirect(&editor_url(id, "")),
        Ok(true) => redirect(&editor_url(id, "html_switched")),
    }
}
