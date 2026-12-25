//! Template pages as visitors read them (roadmap step 10, f80): the list,
//! each page in its layout, and the pictures on it.
//!
//! Anyone may open these addresses; what they show is decided by the access
//! check for the person asking. A page the visitor may not see answers
//! exactly as a page that doesn't exist does, except that a visitor who
//! isn't signed in is offered the sign-in page first.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::Session;
use crate::content::body::{Block, Inline, Line, parse};
use crate::content::{Layout, PageId, PageInfo};
use crate::web::Context;
use crate::web::hosted::redirect_answer;
use crate::web::pages::common::{
    ADMIN_PAGE, CONTACT, PAGE_PICTURE, PAGE_PREFIX, PAGES, answer, problem_for, redirect,
    server_error, sign_in_then, with_status,
};
use crate::web::seo;
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, PRIVATE_NO_CACHE, Problem, TextField, Ui, field_problem, hidden_field,
    notice, page, page_titled, page_with_meta, submit_button, text_field,
};

pub fn page_url(slug: &str) -> String {
    format!("{}{}", PAGE_PREFIX, slug)
}

/// `GET /pages`: the pages this visitor may read, in the admin's order.
pub async fn index(context: Context) -> Response {
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    let pages = match context.state.pages().menu(&viewer).await {
        Err(error) => return server_error(error),
        Ok(pages) => pages,
    };
    if pages.is_empty() && context.session.is_none() {
        return redirect(&sign_in_then(PAGES));
    }
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::PagesTitle)) }
        @if pages.is_empty() {
            p { (ui.t(Text::NoPagesYet)) }
        } @else {
            ul {
                @for entry in &pages {
                    li { a href=(page_url(&entry.slug)) { (entry.title) } }
                }
            }
        }
    };
    page(&ui, Text::PagesTitle, false, main)
}

/// `GET /p/{slug}`.
pub async fn show(Path(slug): Path<String>, context: Context) -> Response {
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    match context.state.pages().by_slug(&viewer, &slug).await {
        Err(error) => server_error(error),
        Ok(Some(found)) => draw(&context, &found).await,
        Ok(None) => match gone_for_good(&context, &slug).await {
            Err(response) => *response,
            Ok(Some(target)) => redirect_answer(&target),
            Ok(None) if context.session.is_none() => redirect(&sign_in_then(&Ui::current().here)),
            Ok(None) => not_found(),
        },
    }
}

/// A redirect for a page that doesn't exist at all (a renamed page, say).
/// A page that exists but this visitor may not see is never redirected, so
/// a redirect can't be used to tell it apart from one that isn't there.
async fn gone_for_good(
    context: &Context,
    slug: &str,
) -> Result<Option<crate::redirects::Target>, Box<Response>> {
    match context.state.pages().slug_exists(slug).await {
        Err(error) => return Err(Box::new(server_error(error))),
        Ok(true) => return Ok(None),
        Ok(false) => {}
    }
    // `slug` was decoded once already (by the router), and `find` decodes
    // the path it is given. Encoded again, `/p/%2573ecret` is looked up as
    // the page "%73ecret" and never as "secret".
    let raw = page_url(
        &percent_encoding::utf8_percent_encode(slug, percent_encoding::NON_ALPHANUMERIC)
            .to_string(),
    );
    context
        .state
        .redirects()
        .find(crate::redirects::Place::Bottleship, &raw)
        .await
        .map_err(|error| Box::new(server_error(error)))
}

/// A whole page in its layout, with Bottleship's menu for people signed in. A
/// page open to everyone also carries the tags for search engines and link
/// previews.
pub async fn draw(context: &Context, found: &PageInfo) -> Response {
    let shown = ContactShown {
        sent: context.query.get("sent") == Some("1"),
        ..ContactShown::default()
    };
    draw_with(context, found, true, &shown).await
}

/// [`draw`] without the tags for search engines: for a page shown in place of
/// another (the "page not found" page).
pub async fn draw_plain(context: &Context, found: &PageInfo) -> Response {
    draw_with(context, found, false, &ContactShown::default()).await
}

/// How a page's contact form is shown: fresh, just sent, or with problems
/// and what was typed kept.
#[derive(Default)]
pub struct ContactShown {
    pub sent: bool,
    pub problems: Vec<Problem>,
    pub notice: Option<Text>,
    pub kept: crate::contact::Sent,
}

async fn draw_with(
    context: &Context,
    found: &PageInfo,
    shared: bool,
    shown: &ContactShown,
) -> Response {
    // A page showing its HTML (#464): full screen, the HTML alone; or in a
    // sandboxed frame inside the site's menu. With no HTML uploaded yet, its
    // text is shown.
    let secret = match crate::web::page_files::live_secret(context, found).await {
        Err(error) => return server_error(error),
        Ok(secret) => secret,
    };
    if let Some(secret) = &secret
        && !found.framed
    {
        if let Some(cleared) = crate::web::page_files::clear_referrer(context) {
            return cleared;
        }
        // Someone not signed in, on a page asking for the sign-in box
        // (#461): the page behind Bottleship's own box.
        if context.session.is_none()
            && let Some(place) = crate::web::page_files::sign_in_place(context, secret).await
        {
            return super::sign_in::over_page(context, &found.title, secret, place).await;
        }
        if let Some(response) = crate::web::page_files::full_screen(context, secret).await {
            return response;
        }
    }
    let framed = secret.filter(|_| found.framed);
    let pictures = match context.state.pages().picture_names(found.id).await {
        Err(error) => return server_error(error),
        Ok(names) => names,
    };
    let ui = Ui::current();
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    let mut collections = super::collection_blocks::draw_for_page(
        &context.state,
        &ui,
        &found.body,
        &viewer,
        &context.query,
    )
    .await;
    let is_admin = matches!(
        context.session,
        Some(Session::Admin(_) | Session::TwoStepAdmin(_))
    );
    // Status lines (#323): drawn only here, on real pages, under the page's
    // own access rule (checked by whoever got `found`).
    collections.extend(
        super::uptime_pages::snippet_rows(&context.state, &ui, &found.body, is_admin).await,
    );
    // The other sites this site allows files from (#464), for the Privacy
    // page.
    if crate::content::body::has_outside_services(&found.body) {
        match context.sites().allowed_everywhere().await {
            Err(error) => return server_error(error),
            Ok(hosts) => {
                collections.insert(
                    OUTSIDE_SERVICES_KEY.to_string(),
                    outside_services(&ui, &hosts),
                );
            }
        }
    }
    // Contact forms switched off (#301): the mark draws nothing.
    let contact_on = crate::features::Features::load(&context.state.db)
        .await
        .is_ok_and(|on| on.contact);
    let contact = if contact_on && crate::content::body::has_contact_form(&found.body) {
        let ticket = context
            .state
            .auth
            .contact_tickets()
            .map(|tickets| tickets.make(found.id.get(), crate::web::now()))
            .unwrap_or_default();
        contact_form(&ui, found.id.get(), &ticket, shown)
    } else {
        html! {}
    };
    let main = html! {
        article class=(found.layout.css_class()) {
            h1 { (found.title) }
            @if found.draft {
                p.draft-badge { (ui.t(Text::DraftBadge)) }
            }
            @if is_admin {
                p { a href=(format!("{}?id={}", ADMIN_PAGE, found.id.get())) { (ui.t(Text::EditPageLink)) } }
            }
            @if let Some(secret) = &framed {
                iframe.page-html src=(crate::web::page_files::files_url(secret)) title=(found.title)
                    sandbox=(crate::web::page_files::FRAME_SANDBOX) referrerpolicy="no-referrer" {}
            } @else {
                (layout(&ui, found, &pictures, &collections, &contact))
            }
        }
    };
    let with_frame = |mut response: Response| {
        if framed.is_some()
            && let Some(policy) = crate::web::page_policy_with_own_frames()
        {
            response
                .headers_mut()
                .insert(axum::http::header::CONTENT_SECURITY_POLICY, policy);
            response.extensions_mut().insert(crate::web::OwnPolicy);
        }
        response
    };
    if shared && found.access.is_public() && !found.draft {
        let meta = seo::public_meta(
            context,
            &ui,
            &page_url(&found.slug),
            &found.title,
            &found.description,
        )
        .await;
        return with_frame(seo::indexable(page_with_meta(
            &ui,
            &found.title,
            false,
            main,
            &meta,
        )));
    }
    with_frame(page_titled(&ui, &found.title, false, main))
}

/// Where the drawn list of outside services is kept among the blocks drawn
/// beforehand (a collection's name never has a colon).
const OUTSIDE_SERVICES_KEY: &str = "outside:services";

/// The other sites this site allows files from, with the company behind a
/// known tracker, or that there are none.
fn outside_services(ui: &Ui, hosts: &[String]) -> Markup {
    html! {
        @if hosts.is_empty() {
            p { (ui.t(Text::OutsideServicesNone)) }
        } @else {
            p { (ui.t(Text::OutsideServicesIntro)) }
            ul.outside-services {
                @for host in hosts {
                    li {
                        code { (host) }
                        @if let Some(company) = crate::sites::trackers::company(host) {
                            span.muted { (ui.t_with(Text::OutsideServicesCompany, company)) }
                        }
                    }
                }
            }
        }
    }
}

/// The blocks, arranged the way the page's layout says.
fn layout(
    ui: &Ui,
    found: &PageInfo,
    pictures: &[String],
    collections: &super::collection_blocks::Drawn,
    contact: &Markup,
) -> Markup {
    let blocks = parse(&found.body);
    let draw = |blocks: &[Block]| draw_blocks(found.id, blocks, pictures, collections, contact);
    // Splits the page at each big (`# `) heading: what comes before the
    // first one, then each heading with the blocks under it.
    let (intro, sections) = sections(&blocks);
    match found.layout {
        Layout::Plain => draw(&blocks),
        Layout::Help => html! {
            (draw(intro))
            @if !sections.is_empty() {
                nav.page-contents aria-labelledby="contents-heading" {
                    h2 #contents-heading { (ui.t(Text::OnThisPage)) }
                    ul {
                        @for (index, (heading, _)) in sections.iter().enumerate() {
                            li { a href=(format!("#section-{}", index + 1)) { (heading) } }
                        }
                    }
                }
                @for (index, (heading, blocks)) in sections.iter().enumerate() {
                    section {
                        h2 id=(format!("section-{}", index + 1)) { (heading) }
                        (draw(blocks))
                    }
                }
            }
        },
        Layout::Faq => html! {
            (draw(intro))
            @for (question, answer) in &sections {
                details.faq {
                    summary { (question) }
                    (draw(answer))
                }
            }
        },
    }
}

type Section<'a> = (&'a str, &'a [Block]);

fn sections(blocks: &[Block]) -> (&[Block], Vec<Section<'_>>) {
    let starts: Vec<usize> = blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| matches!(block, Block::Heading { level: 1, .. }))
        .map(|(index, _)| index)
        .collect();
    let Some(&first) = starts.first() else {
        return (blocks, Vec::new());
    };
    let mut found = Vec::new();
    for (number, &start) in starts.iter().enumerate() {
        let end = starts.get(number + 1).copied().unwrap_or(blocks.len());
        if let Some(Block::Heading { text, .. }) = blocks.get(start) {
            found.push((text.as_str(), blocks.get(start + 1..end).unwrap_or(&[])));
        }
    }
    (blocks.get(..first).unwrap_or(&[]), found)
}

/// The admin's sign-in message, in the same simple format as pages (links
/// checked by `safe_link` when parsed). No pictures: the message has none
/// of its own, so any picture line is left out.
pub fn draw_message(text: &str) -> Markup {
    draw_blocks(
        PageId::new(0),
        &parse(text),
        &[],
        &Default::default(),
        &html! {},
    )
}

/// Draws blocks. Every character is escaped by maud. The page's own title
/// is the `h1`, so its headings start at `h2`.
/// The most the tables drawn into one page may add to it, all together.
pub(crate) const MOST_TABLE_BYTES: usize = 4 * 1024 * 1024;

/// Whether one more table drawing still fits on the page, adding it to what
/// is `spent`.
pub(crate) fn room_for(spent: &std::cell::Cell<usize>, drawn: &Markup) -> bool {
    let total = spent.get().saturating_add(drawn.0.len());
    spent.set(total);
    total <= MOST_TABLE_BYTES
}

fn draw_blocks(
    page: PageId,
    blocks: &[Block],
    pictures: &[String],
    collections: &super::collection_blocks::Drawn,
    contact: &Markup,
) -> Markup {
    // Tables drawn beforehand are written wherever a page names them: a page
    // that names one thousands of times must not grow without end.
    let spent = std::cell::Cell::new(0usize);
    html! {
        @for block in blocks {
            @match block {
                Block::Heading { level: 1, text } => h2 { (text) },
                Block::Heading { text, .. } => h3 { (text) },
                Block::Paragraph(lines) => p { (draw_lines(lines)) },
                Block::List(items) => ul {
                    @for item in items { li { (draw_line(item)) } }
                },
                // Drawn beforehand (it needs the database); left out for
                // someone who may not see it, or whose plugin is off.
                Block::ContactForm => (contact),
                // Drawn beforehand: the other sites this site allows (#464).
                Block::OutsideServices => {
                    @if let Some(drawn) = collections.get(OUTSIDE_SERVICES_KEY) { (drawn) }
                }
                Block::Collection(slug) => {
                    @if let Some(drawn) = collections.get(slug).filter(|drawn| room_for(&spent, drawn)) { (drawn) }
                }
                Block::TableView { slug, words } => {
                    @if let Some(drawn) = collections
                        .get(&super::collection_blocks::table_view_key(slug, words))
                        .filter(|drawn| room_for(&spent, drawn)) { (drawn) }
                }
                // Drawn beforehand by the code plugin (step 36), as page
                // text; nothing when it is off, refused or failed.
                Block::PluginBlock(name) => {
                    @if let Some(drawn) = collections.get(&super::collection_blocks::plugin_key(name)) {
                        div.plugin-block { (drawn) }
                    }
                }
                // Drawn beforehand, by pages only: a message, a plugin's
                // text or the status page's own message has none, so
                // nothing is drawn there.
                Block::Status(name) => {
                    @if let Some(drawn) = collections.get(&super::collection_blocks::status_key(name)) { (drawn) }
                }
                Block::Picture { name, description } => {
                    // A picture that hasn't been uploaded is left out.
                    @if pictures.contains(name) {
                        img.page-picture
                            src=(format!(
        "{}?page={}&name={}",
        PAGE_PICTURE,
        page.get(),
        crate::web::form::percent_encode(name)
    ))
                            alt=(description)
                            loading="lazy";
                    }
                }
            }
        }
    }
}

fn draw_lines(lines: &[Line]) -> Markup {
    html! {
        @for (index, line) in lines.iter().enumerate() {
            @if index > 0 { br; }
            (draw_line(line))
        }
    }
}

fn draw_line(line: &Line) -> Markup {
    html! {
        @for piece in line {
            @match piece {
                Inline::Text(text) => (text),
                Inline::Link { text, address } => a href=(address) { (text) },
            }
        }
    }
}

/// `GET /page-picture?page=3&name=cat.jpg`: a picture on a page this
/// visitor may see.
pub async fn picture(context: Context) -> Response {
    let Some(page_id) = context
        .query
        .get("page")
        .and_then(|id| id.parse::<i64>().ok())
        .map(PageId::new)
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let name = context.query.get("name").unwrap_or("").to_string();
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    match context.state.pages().picture(&viewer, page_id, &name).await {
        Err(error) => server_error(error),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Ok(Some((kind, data))) => (
            [
                (CONTENT_TYPE, kind),
                // Pictures may be on private pages: never in a shared cache.
                (CACHE_CONTROL, PRIVATE_NO_CACHE.to_string()),
            ],
            data,
        )
            .into_response(),
    }
}

fn not_found() -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::PageNotFoundTitle)) }
        p { (ui.t(Text::PageNotFoundBody)) }
        p { a href=(PAGES) { (ui.t(Text::NavPages)) } }
    };
    with_status(
        StatusCode::NOT_FOUND,
        page(&ui, Text::PageNotFoundTitle, false, main),
    )
}

/// A page's contact form (step 33). Works without JavaScript.
fn contact_form(ui: &Ui, page: i64, ticket: &str, shown: &ContactShown) -> Markup {
    html! {
        section.contact-form #contact aria-labelledby="contact-heading" {
            h2 #contact-heading { (ui.t(Text::ContactHeading)) }
            @if shown.sent {
                (notice(ui, NoticeKind::Done, Text::ContactSent))
            }
            @if let Some(said) = shown.notice {
                (notice(ui, NoticeKind::Important, said))
            }
            (crate::web::ui::problem_list(ui, &shown.problems))
            form method="post" action=(CONTACT) novalidate {
                (hidden_field("page", &page.to_string()))
                (hidden_field("ticket", ticket))
                (text_field(ui, &TextField {
                    name: "name",
                    label: Text::ContactNameLabel,
                    hint: None,
                    value: &shown.kept.name,
                    problem: problem_for(&shown.problems, "name"),
                    autocomplete: "name",
                    input: InputKind::Text,
                }))
                (text_field(ui, &TextField {
                    name: "reply_to",
                    label: Text::ContactReplyLabel,
                    hint: Some(Text::ContactReplyHint),
                    value: &shown.kept.reply_to,
                    problem: problem_for(&shown.problems, "reply_to"),
                    autocomplete: "email",
                    input: InputKind::Username,
                }))
                // People never see or fill this one; programs that fill
                // every box do (dropped quietly).
                div.contact-extra aria-hidden="true" {
                    label for="website" { (ui.t(Text::ContactExtraLabel)) }
                    input #website type="text" name="website" value="" tabindex="-1" autocomplete="off";
                }
                @let problem = problem_for(&shown.problems, "message");
                div.field.field-has-problem[problem.is_some()] {
                    label.label for="message" { (ui.t(Text::ContactMessageLabel)) }
                    @if let Some(problem) = problem {
                        (field_problem(ui, Some("message-problem"), problem))
                    }
                    textarea.text-input #message name="message" rows="8"
                        maxlength=(crate::contact::MAX_BODY)
                        aria-describedby=[problem.map(|_| "message-problem")]
                        aria-invalid=[problem.map(|_| "true")] { (shown.kept.body) }
                }
                (submit_button(ui, Text::ContactSendButton))
            }
        }
    }
}

/// `POST /contact`: a message from a page's contact form. Public input:
/// every field is checked and capped, and nothing typed goes into a mail
/// header.
pub async fn contact(posted: crate::web::Posted) -> Response {
    use crate::contact::{Received, Sent, SentProblem, TicketRefused};
    let crate::web::Posted { context, answers } = posted;
    // Switched off in Optional features (#301): nothing is here.
    match crate::features::Features::load(&context.state.db).await {
        Ok(on) if on.contact => {}
        Ok(_) => return not_found(),
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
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
    let page_id: i64 = answer(&answers, "page").parse().unwrap_or(0);
    // Only a page this visitor may see, and that has a form.
    let found = match context
        .state
        .pages()
        .by_id(&viewer, PageId::new(page_id))
        .await
    {
        Err(error) => return server_error(error),
        Ok(Some(found)) if crate::content::body::has_contact_form(&found.body) => found,
        Ok(_) => return not_found(),
    };
    let back = [page_url(&found.slug).as_str(), "?sent=1#contact"].concat();
    // The hidden box filled: most likely a program. The message goes
    // through every check and limit, then is held with the likely spam.
    let sent = Sent::new(
        answer(&answers, "name"),
        answer(&answers, "reply_to"),
        answer(&answers, "message"),
    )
    .with_trap(!answer(&answers, "website").is_empty());
    let now = crate::web::now();
    let ticket = context
        .state
        .auth
        .contact_tickets()
        .map_or(Err(TicketRefused::Bad), |tickets| {
            tickets.check(answer(&answers, "ticket"), found.id.get(), now)
        });
    let again = |shown: ContactShown| {
        let context = &context;
        let found = &found;
        async move {
            let mut response = draw_with(context, found, false, &shown).await;
            if response.status() == StatusCode::OK {
                *response.status_mut() = StatusCode::UNPROCESSABLE_ENTITY;
            }
            response
        }
    };
    match ticket {
        Ok(()) => {}
        Err(TicketRefused::Bad | TicketRefused::TooOld) => {
            return again(ContactShown {
                notice: Some(Text::ContactFormOld),
                kept: sent,
                ..ContactShown::default()
            })
            .await;
        }
        Err(TicketRefused::TooFast) => {
            return again(ContactShown {
                notice: Some(Text::ContactTooFast),
                kept: sent,
                ..ContactShown::default()
            })
            .await;
        }
    }
    let problems: Vec<Problem> = sent
        .problems()
        .into_iter()
        .map(|problem| match problem {
            SentProblem::NoMessage => Problem {
                field: "message",
                text: Text::ContactNoMessage,
            },
            SentProblem::MessageTooLong => Problem {
                field: "message",
                text: Text::ContactMessageTooLong {
                    most: crate::contact::MAX_BODY,
                },
            },
            SentProblem::NameTooLong => Problem {
                field: "name",
                text: Text::ContactNameTooLong,
            },
            SentProblem::ReplyToOdd => Problem {
                field: "reply_to",
                text: Text::ContactReplyOdd,
            },
        })
        .collect();
    if !problems.is_empty() {
        return again(ContactShown {
            problems,
            kept: sent,
            ..ContactShown::default()
        })
        .await;
    }
    let (page, title, from) = (found.id.get(), found.title.clone(), context.from);
    let kept = sent.clone();
    let received = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let received = crate::contact::receive(&transaction, (page, &title), &kept, from, now)?;
            transaction.commit()?;
            Ok(received)
        })
        .await;
    match received {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Received::TooMany) => {
            again(ContactShown {
                notice: Some(Text::ContactTooMany),
                kept: sent,
                ..ContactShown::default()
            })
            .await
        }
        Ok(Received::Kept {
            email_to,
            last_this_hour,
            ..
        }) => {
            if !email_to.is_empty() {
                let state = context.state.clone();
                let (subject, body) =
                    crate::contact::email_text(&found.title, &sent, last_this_hour);
                tokio::spawn(async move {
                    if !state.mail.is_set_up().await.unwrap_or(false) {
                        return;
                    }
                    let messages: Vec<_> = email_to
                        .iter()
                        .filter_map(|to| crate::mail::Message::new(to, &subject, &body).ok())
                        .collect();
                    if let Err(error) = state.mail.send_all(messages, crate::web::now()).await {
                        crate::mail::log_failure(&error);
                    }
                });
            }
            redirect(&back)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_drawn_into_one_page_stop_at_the_limit() {
        let spent = std::cell::Cell::new(0);
        let big = maud::PreEscaped("x".repeat(MOST_TABLE_BYTES / 2 + 1));
        assert!(room_for(&spent, &big));
        // The same table named again goes over: it is left out, as is every
        // later one.
        assert!(!room_for(&spent, &big));
        assert!(!room_for(&spent, &maud::PreEscaped("y".to_string())));
    }
}
