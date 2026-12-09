//! The pages an import's Confirm ends on (#296): what was added, what
//! wasn't and why, and which names weren't checked yet. See
//! [`super::admin_homepage`].

use axum::http::StatusCode;
use axum::response::Response;
use maud::{Markup, html};

use crate::dashboards::{Imported, TileRefused};
use crate::web::pages::admin_dashboards::tile_problems;
use crate::web::pages::admin_homepage::{NotAdded, Sorted, skipped_text};
use crate::web::pages::common::{ADMIN_DASHBOARD, ADMIN_HOMEPAGE_IMPORT, with_status};
use crate::web::pages::dashboards::dashboard_url;
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, notice, notice_with, page, screen_reader_context};

/// A name as listed. One of only blank characters would show as nothing.
fn shown(ui: &Ui, name: &str) -> String {
    if name.trim().is_empty() {
        ui.t(Text::ImportBlankName).into_owned()
    } else {
        name.to_string()
    }
}

/// One line of a list: a name, and why it is there.
fn line(ui: &Ui, name: &str, why: Markup) -> Markup {
    html! {
        li { strong { (shown(ui, name)) } (ui.t(Text::ChoiceSeparator)) (why) }
    }
}

/// The tile checks' own words.
fn checks(ui: &Ui, refused: &[TileRefused]) -> Markup {
    html! {
        @for (place, problem) in tile_problems(refused, "").into_iter().enumerate() {
            @if place > 0 { (' ') }
            (ui.t(problem.text))
        }
    }
}

fn reason(ui: &Ui, why: &NotAdded) -> Markup {
    let words = match why {
        NotAdded::LeftOut => Text::ImportLeftOut,
        NotAdded::Skipped(skipped) => skipped_text(*skipped),
        NotAdded::Forbidden => Text::HomepageSkippedForbidden,
        NotAdded::Refused(refused) => return checks(ui, refused),
    };
    html! { (ui.t(words)) }
}

/// What an import did, once it is saved.
pub(super) fn result(ui: &Ui, made: &Imported, sorted: &Sorted<'_>) -> Response {
    let main = html! {
        h1 { (ui.t(Text::ImportDoneTitle)) }
        @match &made.dashboard {
            Some((_, name)) if made.added > 0 => {
                (notice_with(ui, NoticeKind::Done, Text::ImportAdded { count: made.added }, name))
            }
            _ => (notice(ui, NoticeKind::Important, Text::ImportNothingAdded)),
        }
        @if let Some((id, name)) = &made.dashboard {
            p { a href=(dashboard_url(*id)) {
                (ui.t(Text::OpenDashboardLink))
                (screen_reader_context(ui, Text::ForName, name))
            } }
            p { a href=(format!("{}?id={}", ADMIN_DASHBOARD, id.get())) {
                (ui.t(Text::EditTilesLink))
                (screen_reader_context(ui, Text::ForName, name))
            } }
        }
        @if !sorted.not_added.is_empty() {
            h2 { (ui.t(Text::ImportNotAddedHeading)) }
            ul {
                @for (name, why) in &sorted.not_added {
                    (line(ui, name, reason(ui, why)))
                }
            }
        }
        @if !sorted.headings.is_empty() {
            h2 { (ui.t(Text::ImportHeadingsHeading)) }
            p { (ui.t(Text::ImportHeadingsIntro)) }
            ul {
                @for (group, refused) in &sorted.headings {
                    (line(ui, group, checks(ui, refused)))
                }
            }
        }
        @if !sorted.unchecked.is_empty() {
            h2 { (ui.t(Text::ImportUncheckedHeading)) }
            p { (ui.t(Text::ImportUncheckedIntro)) }
            ul {
                @for name in &sorted.unchecked {
                    li { (name) }
                }
            }
        }
        p { a href=(ADMIN_HOMEPAGE_IMPORT) { (ui.t(Text::HomepageImportTitle)) } }
    };
    page(ui, Text::ImportDoneTitle, false, main)
}

/// A page saying nothing was saved, with the way back to the upload form.
/// Its browser-tab title says there is a problem.
fn nothing_saved(ui: &Ui, why: Text) -> Response {
    let main = html! {
        h1 { (ui.t(Text::HomepageImportTitle)) }
        (notice(ui, NoticeKind::Important, why))
        p { a href=(ADMIN_HOMEPAGE_IMPORT) { (ui.t(Text::HomepageImportTitle)) } }
    };
    page(ui, Text::HomepageImportTitle, true, main)
}

/// The chosen dashboard was deleted after the list was shown.
pub(super) fn dashboard_gone(ui: &Ui) -> Response {
    nothing_saved(ui, Text::ImportDashboardGone)
}

/// The save went wrong (already logged by the caller).
pub(super) fn failed(ui: &Ui) -> Response {
    with_status(
        StatusCode::INTERNAL_SERVER_ERROR,
        nothing_saved(ui, Text::ImportFailed),
    )
}
