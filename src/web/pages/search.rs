//! Search as people see it (step 48, 64g): a page with a form, and the same
//! answers as JSON for the dialog `static/shell.js` opens with Ctrl or Cmd
//! and K. What is found is only what this visitor may open: the sidebar's
//! items, the boards and items [`crate::dashboards::Dashboards`] shows them,
//! and the settings pages for admins.

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use maud::html;
use serde_json::{Value, json};

use crate::auth::{AuthError, Session};
use crate::boards::faces::PER_VISITOR_CACHE;
use crate::boards::shape::item_id;
use crate::dashboards::{DashboardId, TileKind};
use crate::hub_site::HubSiteId;
use crate::search::{self, Asked, Engine, Engines, MAX_QUERY_CHARS};
use crate::sidebar::Kind;
use crate::web::Context;
use crate::web::pages::common::{ADMIN_NAV, SEARCH, SITE_NAV, server_error};
use crate::web::pages::dashboards::dashboard_url;
use crate::web::text::Text;
use crate::web::ui::{NEW_TAB_REL, Ui, page, screen_reader_context, submit_button};

#[derive(Debug, Clone)]
struct Hit {
    label: String,
    /// Smaller words: an address, or the board it is on.
    detail: String,
    href: String,
    new_tab: bool,
}

struct Group {
    name: Text,
    hits: Vec<Hit>,
}

fn group(name: Text, all: Vec<Hit>, words: &str) -> Group {
    // The same thing on several boards is one thing.
    let mut once: Vec<Hit> = Vec::new();
    for hit in all {
        if !once
            .iter()
            .any(|kept| kept.href == hit.href && kept.label == hit.label)
        {
            once.push(hit);
        }
    }
    Group {
        name,
        hits: search::best(once, words, |hit| hit.label.as_str()),
    }
}

/// Everything this visitor may find for what they typed.
async fn find(context: &Context, ui: &Ui, typed: &str) -> Result<Vec<Group>, AuthError> {
    let signed_in = context.session.is_some();
    let admin = matches!(
        context.session,
        Some(Session::Admin(_) | Session::TwoStepAdmin(_))
    );
    let asked = search::read(typed);
    let mut groups = Vec::new();
    let engines = if signed_in {
        Engines::new(context.state.db.clone()).list().await?
    } else {
        Vec::new()
    };
    let (words, things, settings) = match &asked {
        Asked::Nothing => return Ok(groups),
        Asked::Engine { keyword, words } => {
            groups.push(Group {
                name: Text::SearchGroupWeb,
                hits: engine_hits(ui, &engines, keyword, words),
            });
            groups.retain(|group| !group.hits.is_empty());
            return Ok(groups);
        }
        Asked::Things(words) => (*words, true, false),
        Asked::Settings(words) => (*words, false, true),
        Asked::Everything(words) => (*words, true, true),
    };
    if things {
        let viewer = context
            .state
            .sites()
            .viewer_for(context.session.as_ref())
            .await?;
        let dashboards = context.state.dashboards();
        let here = context
            .query
            .get("board")
            .and_then(|id| id.parse::<i64>().ok())
            .map(DashboardId::new);
        // Every board this visitor may see with what they may see on it, in
        // one read.
        let boards = dashboards.searchable(&viewer, context.at_home).await?;
        let shape = match here.filter(|here| boards.iter().any(|board| board.id == *here)) {
            Some(here) => Some(dashboards.shape(here).await?),
            None => None,
        };
        let mut on_this_board = Vec::new();
        let mut apps = Vec::new();
        // The board being looked at first, so it is always looked through.
        let (mine, others): (Vec<_>, Vec<_>) =
            boards.iter().partition(|board| Some(board.id) == here);
        for board in mine.into_iter().chain(others).take(search::MAX_BOARDS) {
            for tile in &board.tiles {
                if Some(board.id) == here && !tile.title.is_empty() {
                    let item = item_id(tile.id.get());
                    let tab = shape.as_ref().and_then(|s| s.tab_of_item(tile.id.get()));
                    on_this_board.push(Hit {
                        label: tile.title.clone(),
                        detail: String::new(),
                        href: match tab {
                            Some(tab) => format!("{}&tab={tab}#{item}", dashboard_url(board.id)),
                            None => format!("{}#{item}", dashboard_url(board.id)),
                        },
                        new_tab: false,
                    });
                }
                let opens = matches!(tile.kind, TileKind::App | TileKind::Link | TileKind::Widget)
                    && !tile.address.is_empty();
                if opens {
                    apps.push(Hit {
                        label: tile.title.clone(),
                        detail: board.name.clone(),
                        href: tile.address.clone(),
                        new_tab: true,
                    });
                }
                for bookmark in &tile.bookmarks {
                    apps.push(Hit {
                        label: bookmark.name.clone(),
                        detail: board.name.clone(),
                        href: bookmark.address.clone(),
                        new_tab: true,
                    });
                }
            }
        }
        let of_kind = |wanted: fn(Kind) -> bool| -> Vec<Hit> {
            ui.shell
                .items
                .iter()
                .filter(|entry| wanted(entry.kind))
                .map(|entry| Hit {
                    label: entry.label.clone(),
                    detail: String::new(),
                    href: entry.href.clone(),
                    new_tab: entry.external,
                })
                .collect()
        };
        let mut all_apps = of_kind(|kind| kind == Kind::App);
        all_apps.extend(apps);
        // Items are moved to only where they are: the board being looked at.
        groups.push(group(Text::SearchGroupHere, on_this_board, words));
        groups.push(group(Text::SearchGroupApps, all_apps, words));
        groups.push(group(
            Text::SearchGroupBoards,
            boards
                .iter()
                .map(|board| Hit {
                    label: board.name.clone(),
                    detail: String::new(),
                    href: dashboard_url(board.id),
                    new_tab: false,
                })
                .collect(),
            words,
        ));
        groups.push(group(
            Text::SearchGroupPages,
            of_kind(|kind| matches!(kind, Kind::Page | Kind::Site | Kind::Link)),
            words,
        ));
    }
    // The settings pages are on the main domain only.
    if settings && admin && ui.shell.site == HubSiteId::MAIN {
        // With more sites, a site's own pages open the main site's.
        let main_site = ui
            .shell
            .sites
            .iter()
            .find(|site| site.main && ui.shell.several_sites())
            .map(|site| site.name.to_string())
            .unwrap_or_default();
        let pages = SITE_NAV
            .iter()
            .chain(ADMIN_NAV.iter().flat_map(|(_, links)| links.iter()))
            .chain(crate::web::pages::common::MENU_PAGES.iter())
            .filter(|(href, ..)| {
                crate::web::pages::common::shown(&ui.shell.features, &ui.shell.ghostship, href)
            });
        // Each page is found by its name or by the other words the
        // settings page knows it by ("stacks" finds Containers), names first.
        let mut seen: Vec<&str> = Vec::new();
        let hits: Vec<(Hit, String)> = pages
            .filter(|(href, ..)| {
                let first = !seen.contains(href);
                seen.push(*href);
                first
            })
            .map(|(href, name, _)| {
                let label = ui.t(*name).into_owned();
                let also = crate::web::settings_words::extra_words(*name)
                    .unwrap_or("")
                    .replace(',', crate::machines::words::SPACE);
                let found_by = [label.as_str(), also.as_str()].join(crate::machines::words::SPACE);
                let hit = Hit {
                    label,
                    detail: if SITE_NAV.iter().any(|(site_page, ..)| site_page == href) {
                        main_site.clone()
                    } else {
                        String::new()
                    },
                    href: (*href).to_string(),
                    new_tab: false,
                };
                (hit, found_by)
            })
            .collect();
        let by_name = |(hit, _): &(Hit, String)| search::rank(&hit.label, words).is_some();
        let (named, other): (Vec<_>, Vec<_>) = hits.into_iter().partition(by_name);
        let mut found: Vec<Hit> = search::best(named, words, |(hit, _)| hit.label.as_str())
            .into_iter()
            .chain(search::best(other, words, |(_, found_by)| {
                found_by.as_str()
            }))
            .map(|(hit, _)| hit)
            .collect();
        found.truncate(search::MAX_PER_GROUP);
        groups.push(Group {
            name: Text::SearchGroupSettings,
            hits: found,
        });
    }
    if let Asked::Everything(words) = asked
        && let Some(engine) = engines.iter().find(|engine| engine.is_default)
    {
        groups.push(Group {
            name: Text::SearchGroupWeb,
            hits: vec![engine_hit(ui, engine, words)],
        });
    }
    groups.retain(|group| !group.hits.is_empty());
    Ok(groups)
}

fn engine_hit(ui: &Ui, engine: &Engine, words: &str) -> Hit {
    Hit {
        label: ui.t_with(Text::SearchWith, &engine.name),
        detail: words.to_string(),
        href: engine.address(words),
        new_tab: true,
    }
}

/// `!ddg cats`: that engine. `!d` or `!`: the engines it could be, searching
/// for what was typed after it.
fn engine_hits(ui: &Ui, engines: &[Engine], keyword: &str, words: &str) -> Vec<Hit> {
    let exact = engines.iter().find(|engine| engine.keyword == keyword);
    if let Some(engine) = exact
        && !words.is_empty()
    {
        return vec![engine_hit(ui, engine, words)];
    }
    engines
        .iter()
        .filter(|engine| engine.keyword.starts_with(keyword))
        .take(search::MAX_PER_GROUP)
        .map(|engine| {
            let mut hit = engine_hit(ui, engine, words);
            hit.detail = engine.typed(words);
            if words.is_empty() {
                hit.href = engine.front_page();
            }
            hit
        })
        .collect()
}

fn typed(context: &Context) -> String {
    context
        .query
        .get("q")
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_QUERY_CHARS)
        .collect()
}

/// `GET /search?q=plex`.
pub async fn show(context: Context) -> Response {
    let ui = Ui::current();
    let typed = typed(&context);
    let groups = match find(&context, &ui, &typed).await {
        Err(error) => return server_error(error),
        Ok(groups) => groups,
    };
    let main = html! {
        h1 { (ui.t(Text::SearchTitle)) }
        form.search-form role="search" method="get" action=(SEARCH) {
            div.field {
                label.label for="q" { (ui.t(if context.session.is_some() { Text::SearchLabel } else { Text::SearchLabelSignedOut })) }
                p.hint #q-hint { (ui.t(if context.session.is_some() { Text::SearchHint } else { Text::SearchHintSignedOut })) }
                input.text-input #q type="search" name="q" value=(typed) maxlength=(MAX_QUERY_CHARS)
                    aria-describedby="q-hint" autocomplete="off" spellcheck="false";
            }
            (submit_button(&ui, Text::SearchButton))
        }
        @if groups.is_empty() && !typed.trim().is_empty() {
            p role="status" { (ui.t(Text::SearchNothing)) }
        }
        @for group in &groups {
            section aria-label=(ui.t(group.name)) {
                h2 { (ui.t(group.name)) }
                ul.search-hits {
                    @for hit in &group.hits {
                        li {
                            @if hit.new_tab {
                                a href=(hit.href) target="_blank" rel=(NEW_TAB_REL) {
                                    (hit.label)
                                    (screen_reader_context(&ui, Text::OpensInNewTab, ""))
                                }
                            } @else {
                                a href=(hit.href) { (hit.label) }
                            }
                            @if !hit.detail.is_empty() { (' ') span.tile-host { (hit.detail) } }
                        }
                    }
                }
            }
        }
    };
    page(&ui, Text::SearchTitle, false, main)
}

/// `GET /search.json?q=plex&board=3`, for the dialog.
pub async fn answers(context: Context) -> Response {
    let ui = Ui::current();
    let typed = typed(&context);
    let groups = match find(&context, &ui, &typed).await {
        Err(error) => return server_error(error),
        Ok(groups) => groups,
    };
    let groups: Vec<Value> = groups
        .iter()
        .map(|group| {
            let hits: Vec<Value> = group
                .hits
                .iter()
                .map(|hit| {
                    json!({
                        "label": hit.label, "detail": hit.detail,
                        "href": hit.href, "new_tab": hit.new_tab,
                    })
                })
                .collect();
            json!({ "name": ui.t(group.name), "hits": hits })
        })
        .collect();
    (
        [
            (CONTENT_TYPE, "application/json"),
            // What is found differs per visitor.
            (CACHE_CONTROL, PER_VISITOR_CACHE),
        ],
        json!({ "groups": groups }).to_string(),
    )
        .into_response()
}
