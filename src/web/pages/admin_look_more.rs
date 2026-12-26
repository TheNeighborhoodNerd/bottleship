//! "Get more themes" (0.0.6), a tab of Appearance: the themes on the signed
//! list, a closer look at one, and "Get". The admin's browser only ever asks
//! Bottleship; Bottleship asks the themes' site, and only when an admin opens
//! Appearance (any of its tabs) or presses a button under this one. Getting a
//! theme changes no look: it is applied on the Theme tab.

use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::auth::theme_downloads::Kept;
use crate::library::{LibraryRefused, older};
use crate::theme::downloads::{Downloads, Refused, Theme, Version};
use crate::web::pages::admin_look::look_tabs;
use crate::web::pages::common::{
    ADMIN_LOOK, ADMIN_LOOK_MORE, ADMIN_LOOK_MORE_GET, ADMIN_LOOK_MORE_PICTURE, answer, redirect,
    server_error,
};
use crate::web::pages::machines_shared::shown_time;
use crate::web::text::Text;
use crate::web::ui::{PageHead, Ui, hidden_field, page, page_head, screen_reader_context};
use crate::web::{Context, Posted, now};

/// Words for why there is no list, or no theme.
fn problem(refused: &Refused) -> Text {
    match refused {
        Refused::Files(LibraryRefused::NotListed) => Text::MoreThemesGone,
        Refused::Files(LibraryRefused::Address) => Text::MoreThemesNotHttps,
        Refused::Files(LibraryRefused::Unreachable(_)) => Text::MoreThemesNoAnswer,
        Refused::Files(LibraryRefused::Status(_)) => Text::MoreThemesNotSent,
        Refused::Files(LibraryRefused::BadSignature) => Text::MoreThemesNotSigned,
        Refused::Files(LibraryRefused::Older) => Text::MoreThemesOlder,
        Refused::Files(LibraryRefused::Unreadable) => Text::MoreThemesUnreadable,
        Refused::Files(LibraryRefused::WrongFile) => Text::MoreThemesWrongFile,
        Refused::NeedsNewer(_) => Text::MoreThemesNeedsNewer,
        Refused::Package(_) | Refused::NotAsListed => Text::MoreThemesFaulty,
        Refused::NotSaved(_) => Text::MoreThemesNotSaved,
    }
}

fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

fn frame(ui: &Ui, downloads: &Downloads, main: Markup) -> Response {
    let lead = ui.t_with(Text::MoreThemesLead, downloads.site());
    let main = html! {
        (page_head(ui, &ui.t(Text::LookTitle), PageHead::lead(lead)))
        (look_tabs(ui, ADMIN_LOOK_MORE))
        (main)
    };
    page(ui, Text::MoreThemesTab, false, main)
}

fn refused_page(ui: &Ui, downloads: &Downloads, refused: &Refused) -> Response {
    if let Some(detail) = refused.detail() {
        crate::web::log_problem(&detail);
    }
    frame(
        ui,
        downloads,
        html! {
            p.notice.notice-important role="alert" {
                strong.notice-label { (ui.t(Text::NoticeImportant)) } (' ')
                (ui.t_with(problem(refused), downloads.site()))
            }
            p { a.button.button-secondary href=(ADMIN_LOOK_MORE) { (ui.t(Text::MoreThemesAgain)) } }
        },
    )
}

/// The database would not take the theme: most likely a full disk.
fn not_saved_page(ui: &Ui, downloads: &Downloads) -> Response {
    let main = html! {
        p.notice.notice-important role="alert" {
            strong.notice-label { (ui.t(Text::NoticeImportant)) } (' ')
            (ui.t(Text::MoreThemesNotSaved))
        }
        p { a.button.button-secondary href=(ADMIN_LOOK_MORE) { (ui.t(Text::MoreThemesAgain)) } }
    };
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        frame(ui, downloads, main),
    )
        .into_response()
}

/// The address of a theme's picture, by its place in the list.
fn picture(theme: &Theme, version: &Version, at: usize) -> String {
    let made = version.previews.get(at).map_or("", |found| &found.sha256);
    let (at, made) = (at.to_string(), made.get(..12).unwrap_or(""));
    [
        ADMIN_LOOK_MORE_PICTURE,
        "?theme=",
        &theme.key,
        "&picture=",
        &at,
        "&v=",
        made,
    ]
    .concat()
}

fn closer(theme: &Theme) -> String {
    [ADMIN_LOOK_MORE, "?theme=", &theme.key].concat()
}

/// Opening another tab of Appearance asks for the list behind the page, so
/// this tab has it up to date.
pub(crate) fn ask_behind(context: &Context) {
    if let Some(downloads) = &context.state.themes {
        downloads.ask_behind(&context.state.db);
    }
}

/// `GET /admin/look/more`: the list, or with `?theme=` one theme.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let Some(downloads) = &context.state.themes else {
        return redirect(ADMIN_LOOK);
    };
    let ui = Ui::current();
    let shown = downloads.shown(&context.state.db).await;
    let Some(list) = shown.list else {
        return match shown.failed {
            Some(refused) => refused_page(&ui, downloads, &refused),
            None => redirect(ADMIN_LOOK),
        };
    };
    if let Some(key) = context.query.get("theme") {
        let Some(theme) = list.themes.iter().find(|theme| theme.key == key) else {
            return refused_page(&ui, downloads, &LibraryRefused::NotListed.into());
        };
        return one(&ui, &context, downloads, theme).await;
    }
    frame(
        &ui,
        downloads,
        html! {
            @if let Some(refused) = &shown.failed {
                (kept_notice(&ui, downloads, refused, shown.got))
            }
            @if list.themes.is_empty() {
                p { (ui.t(Text::MoreThemesNone)) }
            }
            div.theme-grid {
                @for theme in &list.themes {
                    (card(&ui, theme))
                }
            }
        },
    )
}

/// Asking gave no list: why, above the list from before and when that was
/// got.
fn kept_notice(ui: &Ui, downloads: &Downloads, refused: &Refused, got: Option<i64>) -> Markup {
    if let Some(detail) = refused.detail() {
        crate::web::log_problem(&detail);
    }
    // "No answer" alone says there is no list to show.
    let why = match refused {
        Refused::Files(LibraryRefused::Unreachable(_)) => Text::MoreThemesNoAnswerKept,
        other => problem(other),
    };
    html! {
        p.notice.notice-important role="alert" {
            strong.notice-label { (ui.t(Text::NoticeImportant)) } (' ')
            (ui.t_with(why, downloads.site())) (' ')
            (ui.t_with(Text::MoreThemesListKept, &shown_time(got)))
        }
    }
}

fn card(ui: &Ui, theme: &Theme) -> Markup {
    let version = theme.newest_for(crate::VERSION);
    html! {
        div.theme-card {
            @if let Some(version) = version.filter(|version| !version.previews.is_empty()) {
                div.theme-previews {
                    img.theme-preview.theme-picture src=(picture(theme, version, 0)) alt=""
                        width="500" height="300" loading="lazy" decoding="async";
                }
            }
            div.theme-words {
                p.theme-name { strong { (theme.name) } }
                p.hint { (ui.t_with(Text::MoreThemesBy, &theme.artist)) }
                p.hint { (theme.description) }
            }
            div.theme-apply {
                a.button.button-secondary href=(closer(theme)) {
                    (ui.t(Text::MoreThemesCloser))
                    (screen_reader_context(ui, Text::ForName, &theme.name))
                }
            }
        }
    }
}

/// One theme: a big picture, who made it, its licence, and "Get".
async fn one(ui: &Ui, context: &Context, downloads: &Downloads, theme: &Theme) -> Response {
    let Some(version) = theme.newest_for(crate::VERSION) else {
        return refused_page(ui, downloads, &Refused::NeedsNewer(String::new()));
    };
    let have = match context.state.auth.downloaded_theme(&theme.key).await {
        Err(error) => return server_error(error),
        Ok(have) => have.map(|have| have.about.version),
    };
    let built_in = crate::theme::builtin::get(&theme.key).is_some();
    let licence = match downloads.licence(version).await {
        Err(refused) => return refused_page(ui, downloads, &refused),
        Ok(licence) => licence,
    };
    let shown = context
        .query
        .get("picture")
        .and_then(|at| at.parse::<usize>().ok())
        .filter(|at| *at < version.previews.len())
        .unwrap_or(0);
    let size = crate::web::pieces::words::bytes(version.bytes as f64);
    let main = html! {
        p { a href=(ADMIN_LOOK_MORE) { (ui.t(Text::MoreThemesAll)) } }
        div.theme-closer {
            @if let Some(preview) = version.previews.get(shown) {
                @let src = picture(theme, version, shown);
                figure {
                    a href=(src) { img src=(src) alt=(theme.name) width="1000" height="600"; }
                    figcaption.hint { (preview.name) }
                }
            }
            div {
                h2 { (theme.name) }
                p { (theme.description) }
                @if built_in {
                    p { (ui.t(Text::MoreThemesBuiltIn)) }
                } @else if have.as_ref().is_some_and(|have| !older(have, &version.version)) {
                    p { (ui.t(Text::MoreThemesHave)) (' ') a href=(ADMIN_LOOK) { (ui.t(Text::LookTabTheme)) } }
                } @else {
                    form method="post" action=(ADMIN_LOOK_MORE_GET) {
                        (hidden_field("theme", &theme.key))
                        button.button type="submit" {
                            @if have.is_some() {
                                (ui.t_with(Text::MoreThemesUpdate, &theme.name))
                            } @else {
                                (ui.t_with(Text::MoreThemesGet, &theme.name))
                            }
                        }
                    }
                    p.hint {
                        @if have.is_some() {
                            (ui.t(Text::MoreThemesUpdateHint))
                        } @else {
                            (ui.t(Text::MoreThemesGetHint))
                        }
                    }
                }
                dl {
                    dt { (ui.t(Text::MoreThemesMadeBy)) } dd { (theme.artist) }
                    dt { (ui.t(Text::MoreThemesLicence)) } dd { (version.licence) }
                    dt { (ui.t(Text::MoreThemesVersion)) } dd { (version.version) }
                    dt { (ui.t(Text::MoreThemesSize)) } dd { (size) }
                }
            }
        }
        @if version.previews.len() > 1 {
            h2.theme-sets-heading { (ui.t(Text::MoreThemesPictures)) }
            ul.theme-shots role="list" {
                @for (at, preview) in version.previews.iter().enumerate() {
                    li {
                        a href=([closer(theme), "&picture=".to_string(), at.to_string()].concat())
                            aria-current=[(at == shown).then_some("true")] {
                            img src=(picture(theme, version, at)) alt="" width="500" height="300"
                                loading="lazy" decoding="async";
                            span { (preview.name) }
                        }
                    }
                }
            }
        }
        details.look-more {
            summary { (ui.t(Text::MoreThemesReadLicence)) }
            pre.theme-licence tabindex="0" { (licence) }
        }
    };
    frame(ui, downloads, main)
}

/// `GET /admin/look/more/picture`: a listed theme's picture, fetched by
/// Bottleship and checked against the signed list.
pub async fn show_picture(_who: AdminSession, context: Context) -> Response {
    let Some(downloads) = &context.state.themes else {
        return not_found();
    };
    let Ok(list) = downloads.recent_list(&context.state.db).await else {
        return not_found();
    };
    let found = context
        .query
        .get("theme")
        .and_then(|key| list.themes.iter().find(|theme| theme.key == key))
        .and_then(|theme| theme.newest_for(crate::VERSION))
        .zip(
            context
                .query
                .get("picture")
                .and_then(|at| at.parse::<usize>().ok()),
        )
        .and_then(|(version, at)| version.previews.get(at));
    let Some(preview) = found else {
        return not_found();
    };
    match downloads.preview(preview).await {
        Err(_) => not_found(),
        Ok(bytes) => (
            [
                (CONTENT_TYPE, "image/webp"),
                (CACHE_CONTROL, crate::web::theme::AN_HOUR),
            ],
            bytes,
        )
            .into_response(),
    }
}

/// `POST /admin/look/more/get`: downloads, checks and keeps one theme.
pub async fn get(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(downloads) = &context.state.themes else {
        return redirect(ADMIN_LOOK);
    };
    let ui = Ui::current();
    let package = match downloads
        .theme(&context.state.db, answer(&answers, "theme"))
        .await
    {
        Err(refused) => return refused_page(&ui, downloads, &refused),
        Ok(package) => package,
    };
    let key = package.manifest.key.clone();
    match context
        .state
        .auth
        .keep_downloaded_theme(&who, package, context.from, now())
        .await
    {
        Err(error) => {
            crate::web::log_problem(&error);
            not_saved_page(&ui, downloads)
        }
        Ok(Kept::KeyTaken) => redirect(&[ADMIN_LOOK, "?notice=theme_taken"].concat()),
        Ok(Kept::New) => redirect(&[ADMIN_LOOK, "?notice=theme_got#theme-", &key].concat()),
        // Sites already using it are drawn in the new version: nothing to apply.
        Ok(Kept::Replaced) => {
            redirect(&[ADMIN_LOOK, "?notice=theme_updated#theme-", &key].concat())
        }
    }
}

/// `POST /admin/look/more/remove`: takes a downloaded theme away.
pub async fn remove(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let key = answer(&answers, "theme");
    match context
        .state
        .auth
        .remove_downloaded_theme(&who, key, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => redirect(&[ADMIN_LOOK, "?notice=package_removed"].concat()),
    }
}
