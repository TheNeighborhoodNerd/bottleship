//! Settings → Proxy → Caddyfile (#515): changing the owner's Caddyfile, where
//! the server allows it ([`crate::caddy::edit`]).
//!
//! The Admin's alone. Whatever is asked for is shown first, before and
//! after; only that page's Save button writes anything, and it asks who they
//! are every time ([`HighRisk`]). The file may hold passwords, so seeing any
//! of it asks for the password every time ([`confirm::password_now`]).

use std::collections::HashMap;

use axum::response::Response;
use maud::{Markup, html};

use crate::apps::AppId;
use crate::auth::{AuthError, TwoStepAdminSession};
use crate::caddy::AdminError;
use crate::caddy::edit::{Change, Compared, Editor, Preview, Problem, compare, mark};
use crate::caddy::layout::{EditRefused, EditableSite, Headings};
use crate::web::clock::Moment;
use crate::web::confirm::{self, Confirmed, HighRisk};
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_APP, ADMIN_CADDY, ADMIN_CADDYFILE, ADMIN_CADDYFILE_PREVIEW, ADMIN_CADDYFILE_SAVE,
    ADMIN_CADDYFILE_TEXT, answer, is_owner, owner_only, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, PageHead, TextField, Ui, hidden_field, notice, page, page_head,
    screen_reader_context, secondary_button, section, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// `GET /admin/caddy/file`.
pub async fn show(who: TwoStepAdminSession, context: Context) -> Response {
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let message = match context.query.get("notice") {
        Some("saved") => Some((NoticeKind::Done, Text::CaddyfileSaved)),
        Some("saved_restart") => Some((NoticeKind::Important, Text::CaddyfileSavedRestart)),
        _ => None,
    };
    render(&context, message, None).await
}

/// `POST /admin/caddy/file/text`: the file in a text box.
pub async fn text(who: TwoStepAdminSession, posted: Posted) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let context = match confirm::password_now(posted, ADMIN_CADDYFILE_TEXT).await {
        Err(asked) => return asked,
        Ok(posted) => posted.context,
    };
    match context.state.caddy.caddyfile_text().await {
        Err(problem) => refused(&context, &problem).await,
        Ok(text) => text_page(&text, &mark(&text), None),
    }
}

/// `POST /admin/caddy/file/preview`: what a change would do.
pub async fn preview(who: TwoStepAdminSession, posted: Posted) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    // Any comparison shows some of the file. A typed one has the file's mark
    // with it, which only someone who opened the file knows.
    let sure = if answer(&posted.answers, "change") == "text" {
        confirm::confirmed(posted, ADMIN_CADDYFILE_PREVIEW).await
    } else {
        confirm::password_now(posted, ADMIN_CADDYFILE_PREVIEW).await
    };
    let Posted { context, answers } = match sure {
        Err(asked) => return asked,
        Ok(posted) => posted,
    };
    let get = |name: &str| answer(&answers, name).to_string();
    let address = get("address");
    let change = match answer(&answers, "change") {
        "text" => Change::Text(get("text")),
        "reformat" => Change::Reformat,
        "organize" => Change::Organize,
        "import" => Change::Import,
        "upstream" => Change::Upstream {
            address,
            to: get("to"),
        },
        "addresses" => Change::Addresses {
            address,
            to: get("to"),
        },
        "gate" => Change::Gate { address, on: true },
        "ungate" => Change::Gate { address, on: false },
        // The Import page's: Bottleship's sign-in in place of Organizr's.
        "switch" => Change::Switch(answers.all("address").map(str::to_string).collect()),
        "remove" => Change::Remove { address },
        "add" => Change::Add {
            address: get("new_address"),
            to: get("to"),
            gated: answer(&answers, "gated") == "1",
        },
        "restore" => Change::Restore(get("id").parse().unwrap_or(0)),
        _ => return redirect(ADMIN_CADDYFILE),
    };
    let ui = Ui::current();
    let (shared, sites, other) = (
        ui.t(Text::CaddyfileHeadingShared),
        ui.t(Text::CaddyfileHeadingSites),
        ui.t(Text::CaddyfileHeadingOther),
    );
    let headings = Headings {
        shared: &shared,
        sites: &sites,
        other_sites: &other,
    };
    let typed = match &change {
        Change::Text(text) => Some(text.clone()),
        _ => None,
    };
    let seen = typed.is_some().then(|| get("mark"));
    let drafted = context
        .state
        .caddy
        .draft(who.account_id(), change, seen.as_deref(), &headings, now())
        .await;
    match (drafted, typed) {
        (Err(error), _) => server_error(error),
        (Ok(Ok(preview)), _) => preview_page(&ui, &preview),
        // What was typed stays in the box.
        (Ok(Err(problem)), Some(typed)) => {
            text_page(&typed, seen.as_deref().unwrap_or_default(), Some(&problem))
        }
        (Ok(Err(problem)), None) => refused(&context, &problem).await,
    }
}

/// `POST /admin/caddy/file/save`: saves what the preview showed.
pub async fn save(who: TwoStepAdminSession, HighRisk(posted): HighRisk) -> Response {
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    // An account may be let off two-factor at home; this never is (#514).
    let auth = &context.state.auth;
    let two_factor = match (
        auth.has_codes(who.account_id()).await,
        auth.passkeys_of(who.account_id()).await,
    ) {
        (Err(error), _) | (_, Err(error)) => return server_error(error),
        (Ok(codes), Ok(passkeys)) => codes || passkeys.iter().any(|passkey| passkey.here),
    };
    if !two_factor {
        let message = Some((NoticeKind::Important, Text::CaddyfileNeedsTwoFactor));
        return render(&context, message, None).await;
    }
    let reload = answer(&answers, "how") != "write";
    let code = answer(&answers, "code");
    match context
        .state
        .caddy
        .save_draft(&who, code, reload, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(())) if reload => redirect(&[ADMIN_CADDYFILE, "?notice=saved"].concat()),
        Ok(Ok(())) => redirect(&[ADMIN_CADDYFILE, "?notice=saved_restart"].concat()),
        Ok(Err(problem)) => refused(&context, &problem).await,
    }
}

/// `POST /admin/caddy/found`: whether sites found in Caddy are added.
pub async fn save_found(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let on = answer(&answers, "add_found") == "1";
    let caddy = &context.state.caddy;
    if let Err(error) = caddy.set_adds_found(&who, on, context.from, now()).await {
        return server_error(error);
    }
    if on && let Err(error) = caddy.add_found(now()).await {
        return server_error(error);
    }
    redirect("/admin/caddy?notice=found&tab=more")
}

/// The part of the Proxy page about sites already in Caddy.
pub fn found_section(ui: &Ui, on: bool, can_change: bool) -> Markup {
    html! {
        p { (ui.t(Text::CaddyFoundIntro)) }
        @if can_change {
            form method="post" action=(crate::web::pages::common::ADMIN_CADDY_FOUND) {
                div.choice {
                    input type="checkbox" id="add_found" name="add_found" value="1" checked[on];
                    label for="add_found" { (ui.t(Text::CaddyFoundLabel)) }
                }
                (secondary_button(ui, Text::SaveRowButton, None))
            }
            p { a href=(ADMIN_CADDYFILE) { (ui.t(Text::CaddyfileLink)) } }
        }
    }
}

// ----- the apps' names ------------------------------------------------------

/// What the sites of a Caddyfile are called, by address (2026-12-24): lists
/// of addresses alone don't say which app is which.
pub(super) struct Names {
    known: HashMap<String, String>,
    /// The apps of the site being edited, which have a page to open here.
    here: HashMap<String, AppId>,
}

impl Names {
    pub(super) async fn read(context: &Context, ui: &Ui) -> Result<Self, AuthError> {
        let apps = context.state.apps();
        let here = apps.in_site(Ui::chosen_site()).list().await?;
        let mut known: HashMap<String, String> = ui
            .shell
            .sites
            .iter()
            .map(|site| (site.domain.to_string(), site.name.to_string()))
            .collect();
        let every = context.state.apps().every_site().await?;
        known.extend(every.into_iter().map(|app| (app.address, app.name)));
        Ok(Self {
            known,
            here: here.into_iter().map(|app| (app.address, app.id)).collect(),
        })
    }

    /// The name of the site at these addresses: that of the app or site
    /// Bottleship knows there, else the one the Import page would give it.
    pub(super) fn cell(&self, addresses: &[String]) -> Markup {
        // Without scheme or port: `http://tv.example.com:8080` is the app at
        // `tv.example.com`.
        let plain: Vec<String> = addresses
            .iter()
            .filter_map(|address| crate::caddy::found::plain_name(address))
            .collect();
        let known = plain
            .iter()
            .find_map(|address| Some((address, self.known.get(address)?)));
        html! {
            @if let Some((address, name)) = known {
                @if let Some(id) = self.here.get(address) {
                    a href=(format!("{}?id={}", ADMIN_APP, id.get())) { (name) }
                } @else { (name) }
            } @else if let Some(address) = plain.first() {
                (crate::caddy::found::name_for(address))
            } @else if let Some(address) = addresses.first() {
                // A wildcard, a bare port or a placeholder: as written.
                (address)
            }
        }
    }
}

// ----- what is shown --------------------------------------------------------

/// Why a change wasn't made, in words, and Caddy's or the server's own words.
fn words(ui: &Ui, problem: &Problem) -> (String, Option<String>) {
    let plain = |text: Text| (ui.t(text).into_owned(), None);
    let with = |text: Text, detail: &str| (ui.t(text).into_owned(), Some(detail.to_string()));
    match problem {
        Problem::Off => plain(Text::CaddyfileOff),
        Problem::Unreadable(detail) => with(Text::CaddyCaddyfileUnreadable, detail),
        Problem::Changed => plain(Text::CaddyfileChanged),
        Problem::Edit(EditRefused::NotUnderstood(at)) => (
            ui.t_with(Text::CaddyfileNotUnderstood, &at.line.to_string()),
            None,
        ),
        Problem::Edit(EditRefused::NoSuchSite) => plain(Text::CaddyfileNoSuchSite),
        Problem::Edit(EditRefused::AlreadyThere) => plain(Text::CaddyfileAlreadyThere),
        Problem::Edit(EditRefused::NotOnePlace) => plain(Text::CaddyfileNotOnePlace),
        Problem::TooBig => plain(Text::CaddyfileTooBig),
        Problem::Nothing => plain(Text::CaddyfileNothing),
        Problem::BadAddress => plain(Text::CaddyfileBadAddress),
        Problem::BadPlace => plain(Text::CaddyfileBadPlace),
        Problem::WouldDiffer => plain(Text::CaddyfileWouldDiffer),
        Problem::ControlAddress => plain(Text::CaddyfileControlAddress),
        Problem::Caddy(AdminError::Refused(detail)) => with(Text::CaddyfileCaddyRefused, detail),
        Problem::Caddy(AdminError::Unreachable { detail, .. }) => {
            with(Text::CaddyfileCaddyUnreachable, detail)
        }
        Problem::CaddyUnsure(detail) => with(Text::CaddyfileCaddyUnsure, detail),
        Problem::NoGate => plain(Text::CaddyfileNoGate),
        Problem::NoDraft => plain(Text::CaddyfileNoDraft),
        Problem::CouldNotWrite(detail) => with(Text::CaddyfileCouldNotWrite, detail),
        Problem::NotPutBack(detail) => with(Text::CaddyfileNotPutBack, detail),
    }
}

fn problem_notice(ui: &Ui, problem: &Problem) -> Markup {
    let (words, detail) = words(ui, problem);
    html! {
        p.notice.notice-important role="alert" {
            strong.notice-label { (ui.t(Text::NoticeImportant)) } "\n" (words)
        }
        @if let Some(detail) = detail {
            pre.config-text tabindex="0" { code { (detail) } }
        }
    }
}

async fn refused(context: &Context, problem: &Problem) -> Response {
    render(context, None, Some(problem)).await
}

async fn render(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problem: Option<&Problem>,
) -> Response {
    let editor = match context.state.caddy.editor().await {
        Err(error) => return server_error(error),
        Ok(editor) => editor,
    };
    let ui = Ui::current();
    let names = match Names::read(context, &ui).await {
        Err(error) => return server_error(error),
        Ok(names) => names,
    };
    let main = html! {
        (page_head(&ui, &ui.t(Text::CaddyfileTitle),
            PageHead::lead(ui.t(Text::CaddyfileIntro)).more(ui.t(Text::CaddyfileHow))))
        @if let Some((kind, text)) = message { (notice(&ui, kind, text)) }
        (super::admin_import_caddy::here_button())
        @match editor {
            Err(Problem::Off) => (off(&ui)),
            Err(why) => (problem_notice(&ui, &why)),
            Ok(editor) => {
                @if let Some(problem) = problem { (problem_notice(&ui, problem)) }
                (parts(&ui, &editor, &names))
            }
        }
        p { a href=(ADMIN_CADDY) { (ui.t(Text::CaddyfileBack)) } }
    };
    page(&ui, Text::CaddyfileTitle, problem.is_some(), main)
}

fn off(ui: &Ui) -> Markup {
    section(
        ui,
        "off",
        Text::CaddyfileOffHeading,
        None,
        html! {
            p { (ui.t(Text::CaddyfileOff)) }
            ol {
                li { (ui.t(Text::CaddyfileOffSetting)) pre.config-text tabindex="0" { code { (crate::caddy::edit::SWITCH) } } }
                li { (ui.t(Text::CaddyfileOffRestart)) }
            }
        },
    )
}

fn parts(ui: &Ui, editor: &Editor, names: &Names) -> Markup {
    html! {
        @if let Err(detail) = &editor.writable {
            (problem_notice(ui, &Problem::CouldNotWrite(detail.clone())))
            p { (ui.t(Text::CaddyfileLetItWrite)) }
        }
        @match &editor.sites {
            Err(at) => (problem_notice(ui, &Problem::Edit(EditRefused::NotUnderstood(*at)))),
            Ok(sites) => (section(ui, "sites", Text::CaddyfileSitesHeading, None, html! {
                @if !editor.has_import {
                    p { (ui.t(Text::CaddyfileImportIntro)) }
                    (change_button(ui, "import", &[], Text::CaddyfileImportButton, None))
                }
                @if !sites.is_empty() {
                    p.hint { (ui.t(Text::CaddyfileAddressesHint)) }
                    (sites_table(ui, sites, names))
                }
                details.look-more {
                    summary { (ui.t(Text::CaddyfileAddHeading)) }
                    (add_form(ui))
                }
            }))
        }
        (section(ui, "tidy", Text::CaddyfileTidyHeading, Some(html! { (ui.t(Text::CaddyfileTidyHint)) }), html! {
            div.row-tools {
                (change_button(ui, "reformat", &[], Text::CaddyfileReformatButton, None))
                (change_button(ui, "organize", &[], Text::CaddyfileOrganizeButton, None))
            }
        }))
        (section(ui, "by-hand", Text::CaddyfileTextHeading, Some(html! { (ui.t(Text::CaddyfileTextHint)) }), html! {
            p { code { (editor.path.display()) } }
            form method="post" action=(ADMIN_CADDYFILE_TEXT) {
                (secondary_button(ui, Text::CaddyfileTextButton, None))
            }
        }))
        @if !editor.backups.is_empty() {
            (section(ui, "earlier", Text::CaddyfileEarlierHeading, Some(html! { (ui.t(Text::CaddyfileEarlierHint)) }), html! {
                ul {
                    @for backup in &editor.backups {
                        @let at = Moment::in_zone(backup.saved_at, &ui.time_zone);
                        li {
                            div.row-tools {
                                time datetime=(at.machine) { (at.shown) }
                                (change_button(ui, "restore", &[("id", &backup.id.to_string())],
                                    Text::CaddyfileRestoreButton, Some(&at.shown)))
                            }
                        }
                    }
                }
            }))
        }
    }
}

/// A button that asks for a change and shows its preview.
fn change_button(
    ui: &Ui,
    change: &str,
    fields: &[(&'static str, &str)],
    text: Text,
    context: Option<&str>,
) -> Markup {
    html! {
        form method="post" action=(ADMIN_CADDYFILE_PREVIEW) {
            (hidden_field("change", change))
            @for (name, value) in fields { (hidden_field(name, value)) }
            (secondary_button(ui, text, context.map(|context| (Text::ForName, context))))
        }
    }
}

fn sites_table(ui: &Ui, sites: &[EditableSite], names: &Names) -> Markup {
    table_box(
        "sites",
        html! {
            table.stack {
                thead {
                    tr {
                        th scope="col" { (ui.t(Text::CaddyExistingApp)) }
                        th scope="col" { (ui.t(Text::CaddyExistingAddress)) }
                        th scope="col" { (ui.t(Text::CaddyExistingSendsTo)) }
                        th scope="col" { (ui.t(Text::CaddyfileSignInColumn)) }
                        th scope="col" { span.visually-hidden { (ui.t(Text::CaddyfileActionsColumn)) } }
                    }
                }
                tbody {
                    @for (index, site) in sites.iter().enumerate() {
                        (site_row(ui, index, site, names))
                    }
                }
            }
        },
    )
}

fn site_row(ui: &Ui, index: usize, site: &EditableSite, names: &Names) -> Markup {
    let here: &[(&'static str, &str)] = &[("address", &site.address)];
    let name = Some(site.address.as_str());
    html! {
        tr {
            th scope="row" { (names.cell(&site.addresses)) }
            td data-label=(ui.t(Text::CaddyExistingAddress)) {
                form.row-tools method="post" action=(ADMIN_CADDYFILE_PREVIEW) {
                    (hidden_field("change", "addresses"))
                    (hidden_field("address", &site.address))
                    @let id = format!("addresses-{index}");
                    label.visually-hidden for=(id) {
                        (ui.t(Text::CaddyExistingAddress))
                        (screen_reader_context(ui, Text::ForName, &site.address))
                    }
                    // One on each line, so that none is cut off. The first line
                    // break after the tag is not part of the text.
                    textarea.text-input.addresses id=(id) name="to" rows=(site.addresses.len()) wrap="off"
                        autocomplete="off" autocapitalize="off" spellcheck="false" { "\n" (site.addresses.join("\n")) }
                    (secondary_button(ui, Text::CaddyfileChangeButton, Some((Text::CaddyExistingAddress, &site.address))))
                }
            }
            td data-label=(ui.t(Text::CaddyExistingSendsTo)) {
                @match &site.upstream {
                    None => (ui.t(Text::CaddyfileByHand)),
                    Some(upstream) => {
                        form.row-tools method="post" action=(ADMIN_CADDYFILE_PREVIEW) {
                            (hidden_field("change", "upstream"))
                            (hidden_field("address", &site.address))
                            @let id = format!("to-{index}");
                            label.visually-hidden for=(id) {
                                (ui.t(Text::CaddyExistingSendsTo))
                                (screen_reader_context(ui, Text::ForName, &site.address))
                            }
                            input.text-input type="text" id=(id) name="to" value=(upstream)
                                autocomplete="off" autocapitalize="off" spellcheck="false";
                            (secondary_button(ui, Text::CaddyfileChangeButton, Some((Text::ForName, &site.address))))
                        }
                    }
                }
            }
            td data-label=(ui.t(Text::CaddyfileSignInColumn)) {
                @if site.gated {
                    p { (ui.t(Text::CaddyExistingGated)) }
                    (change_button(ui, "ungate", here, Text::CaddyfileUngateButton, name))
                } @else {
                    (change_button(ui, "gate", here, Text::CaddyfileGateButton, name))
                }
            }
            td { (change_button(ui, "remove", here, Text::CaddyfileRemoveButton, name)) }
        }
    }
}

fn add_form(ui: &Ui) -> Markup {
    html! {
        form method="post" action=(ADMIN_CADDYFILE_PREVIEW) novalidate {
            (hidden_field("change", "add"))
            (text_field(ui, &TextField {
                name: "new_address",
                label: Text::CaddyfileAddAddress,
                hint: Some(Text::CaddyfileAddAddressHint),
                value: "",
                problem: None,
                autocomplete: "off",
                input: InputKind::Code,
            }))
            (text_field(ui, &TextField {
                name: "to",
                label: Text::CaddyfileAddTo,
                hint: Some(Text::CaddyfileAddToHint),
                value: "",
                problem: None,
                autocomplete: "off",
                input: InputKind::Code,
            }))
            div.choice {
                input type="checkbox" id="gated" name="gated" value="1" checked;
                label for="gated" { (ui.t(Text::CaddyfileAddGated)) }
            }
            (submit_button(ui, Text::CaddyfilePreviewButton))
        }
    }
}

fn text_page(text: &str, mark: &str, problem: Option<&Problem>) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::CaddyfileTextHeading)) }
        @if let Some(problem) = problem { (problem_notice(&ui, problem)) }
        form method="post" action=(ADMIN_CADDYFILE_PREVIEW) novalidate {
            (hidden_field("change", "text"))
            (hidden_field("mark", mark))
            div.field {
                label.label for="text" { (ui.t(Text::CaddyfileTextLabel)) }
                p.hint #text-hint { (ui.t(Text::CaddyfileTextBoxHint)) }
                // The first line break after the tag is not part of the text.
                textarea.text-input.config-edit #text name="text" rows="28" wrap="off"
                    autocapitalize="off" autocomplete="off" spellcheck="false"
                    aria-describedby="text-hint" { "\n" (text) }
            }
            (submit_button(&ui, Text::CaddyfilePreviewButton))
        }
        p { a href=(ADMIN_CADDYFILE) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::CaddyfileTextHeading, problem.is_some(), main)
}

fn preview_page(ui: &Ui, preview: &Preview) -> Response {
    let main = html! {
        h1 { (ui.t(Text::CaddyfilePreviewTitle)) }
        p { (ui.t(Text::CaddyfilePreviewIntro)) }
        @if preview.order_kept { (notice(ui, NoticeKind::Important, Text::CaddyfileOrderKept)) }
        @if preview.loses_import { (notice(ui, NoticeKind::Important, Text::CaddyfileLosesImport)) }
        pre.config-text.diff tabindex="0" {
            code {
                @for line in compare(&preview.before, &preview.after) {
                    @match line {
                        Compared::Same(text) => { (line.sign()) (text) "\n" }
                        Compared::Gone(text) => { del { (line.sign()) (text) } "\n" }
                        Compared::New(text) => { ins { (line.sign()) (text) } "\n" }
                        Compared::Skipped(_) => { (line.sign()) "\n" }
                    }
                }
            }
        }
        form method="post" action=(ADMIN_CADDYFILE_SAVE) {
            (hidden_field("code", &preview.code))
            div.row-tools {
                button.button type="submit" name="how" value="reload" { (ui.t(Text::CaddyfileSaveButton)) }
                button.button.button-secondary type="submit" name="how" value="write" { (ui.t(Text::CaddyfileSaveOnlyButton)) }
            }
        }
        p.hint { (ui.t(Text::CaddyfileSaveOnlyHint)) }
        p { a href=(ADMIN_CADDYFILE) { (ui.t(Text::CancelLink)) } }
    };
    page(ui, Text::CaddyfilePreviewTitle, false, main)
}

#[cfg(test)]
#[path = "../admin_caddyfile_tests.rs"]
mod tests;
