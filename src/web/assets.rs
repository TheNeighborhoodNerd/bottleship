//! The small static files baked into the program: the icon sprite, the
//! shell script and the placeholder brand pictures (step 24).
//!
//! One handler serves them all, looked up in a fixed list, so no request
//! can name a file that isn't on it.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::response::{IntoResponse, Response};

/// Where the icon sprite is served (`<use href="/static/icons/ui.svg#house">`).
pub const SPRITE_PATH: &str = "/static/icons/ui.svg";
/// The shell script: makes the sidebar and theme switches instant.
pub const SHELL_SCRIPT_PATH: &str = "/static/shell.js";
/// The pixel motions (#547); does nothing unless the motion's sheet names it.
pub const MOTION_SCRIPT_PATH: &str = "/static/motion.js";
/// Passes a press on while a page comes in with an animation.
pub const ARRIVE_SCRIPT_PATH: &str = "/static/arrive.js";
/// Futurism's line work (`static/futurism.js`) and the shapes it draws
/// (`static/futurism-lib.js`), loaded on Futurism's pages only: a downloaded
/// theme holds no programs, so they stay in Bottleship.
pub const FUTURISM_SCRIPT_PATH: &str = "/static/futurism.js";
pub const FUTURISM_LIB_SCRIPT_PATH: &str = "/static/futurism-lib.js";
/// The Look page's live accent check (step 24, `static/look.js`).
pub const LOOK_SCRIPT_PATH: &str = "/static/look.js";
/// The theme template's live sample (0.0.5).
pub const THEME_TEMPLATE_SCRIPT_PATH: &str = "/static/theme-template.js";
/// The steps a new person reads: Next waits for the step's own button when the
/// admin asked it to (Join pages, 0.0.5).
pub const STEPS_SCRIPT_PATH: &str = "/static/join-steps.js";
/// Passkeys: adding one, signing in and confirming with one (step 39).
/// The Join pages editor's live preview (Invites, 0.0.5).
pub const JOIN_PREVIEW_SCRIPT_PATH: &str = "/static/join-preview.js";
pub const PASSKEYS_SCRIPT_PATH: &str = "/static/passkeys.js";
/// SimpleWebAuthn's browser part (MIT), kept whole and served from here.
pub const SIMPLEWEBAUTHN_SCRIPT_PATH: &str =
    "/static/vendor/simplewebauthn/browser-14.2.0.umd.min.js";
/// A container's logs refreshing themselves (step 44c).
pub const MACHINE_LOGS_SCRIPT_PATH: &str = "/static/machine-logs.js";
/// The stack editor's line numbers and growing boxes (containers C3).
pub const STACK_EDITOR_SCRIPT_PATH: &str = "/static/stack-editor.js";
/// The Usage page's shared marker over its graphs (#519).
pub const MACHINE_USAGE_SCRIPT_PATH: &str = "/static/machine-usage.js";
/// The shared chart piece's hover and shared marker (src/web/pieces/chart.rs).
pub const CHART_SCRIPT_PATH: &str = crate::web::pieces::chart::SCRIPT_PATH;
pub const MACHINES_LIVE_SCRIPT_PATH: &str = "/static/machines.js";
/// An update's progress, asked for again as it runs (#686).
pub const UPDATE_RUN_SCRIPT_PATH: &str = "/static/update-run.js";
/// "What is changing": the Update button counts the ticked boxes.
pub const CHANGES_SCRIPT_PATH: &str = "/static/changes.js";
/// Status: live heartbeats, a monitor opening in place, changes said (UI overhaul S2-S6).
pub const MONITOR_SCRIPT_PATH: &str = "/static/monitor.js";
/// The Network page's side panel (Network plan, part 4).
pub const NETWORK_PANEL_SCRIPT_PATH: &str = "/static/network-panel.js";
/// The Network page's My diagram: dragging devices.
pub const NETWORK_DIAGRAM_SCRIPT_PATH: &str = "/static/network-diagram.js";
/// Dragging the rows of a settings list into order (2026-12-14).
pub const ROW_ORDER_SCRIPT_PATH: &str = "/static/row-order.js";
/// The Subdomains list: tick all shown, and the number ticked.
pub const SUBDOMAIN_TICKS_SCRIPT_PATH: &str = "/static/subdomain-ticks.js";
/// The sign-in card on a Matrix or Mastodon app (#525, #526).
pub const CHAT_SIGNIN_SCRIPT_PATH: &str = "/static/chat-signin.js";
/// The Add a tile form (#644): a connected app picks its own app kind.
pub const TILE_FORM_SCRIPT_PATH: &str = "/static/tile-form.js";
/// A check's badge form: the picture follows the choices.
pub const BADGE_FORM_SCRIPT_PATH: &str = "/static/badge-form.js";
/// Quiet hours' line of the night (2026-12-23).
pub const QUIET_HOURS_SCRIPT_PATH: &str = "/static/quiet-hours.js";
/// "Choose from a host" on Import (2026-12-25).
pub const IMPORT_KNOWN_SCRIPT_PATH: &str = "/static/import-known.js";
/// The settings pages' save bar (#524).
pub const SETTINGS_BAR_SCRIPT_PATH: &str = "/static/settings-bar.js";
/// The Network page's drawn map: layout, zoom, fold, traffic (2026-12-12).
pub const NETWORK_GRAPH_SCRIPT_PATH: &str = "/static/network-graph.js";
/// The drawn map's traffic, painted on canvases; runs after the map's script.
pub const NETWORK_FLOW_SCRIPT_PATH: &str = "/static/network-flow.js";
/// Find on the drawn map (#594); runs after the map's script.
pub const NETWORK_FIND_SCRIPT_PATH: &str = "/static/network-find.js";
/// The Map page: closer, further away and dragging (#517).
pub const MAP_SCRIPT_PATH: &str = "/static/map.js";
/// Default's globe behind the top of a dashboard (2026-12-19): d3-array,
/// d3-geo and topojson-client (ISC), then our own script. They run in this
/// order.
pub const GLOBE_SCRIPTS: [&str; 4] = [
    "/static/vendor/d3/d3-array-3.2.5.min.js",
    "/static/vendor/d3/d3-geo-3.1.2.min.js",
    "/static/vendor/d3/topojson-client-3.1.0.min.js",
    "/static/globe.js",
];
/// The Map's Streams view (#517): the same d3 files, then our own script.
pub const STREAMS_SCRIPTS: [&str; 4] = [
    "/static/vendor/d3/d3-array-3.2.5.min.js",
    "/static/vendor/d3/d3-geo-3.1.2.min.js",
    "/static/vendor/d3/topojson-client-3.1.0.min.js",
    "/static/streams.js",
];
/// States and provinces of the large countries (Natural Earth, public
/// domain), for shading where viewers are.
pub const STATES_PATH: &str = "/static/vendor/natural-earth/states-50m.json";
/// The Earth's land and borders: Natural Earth, as `world-atlas` packs it.
pub const WORLD_ATLAS_PATH: &str = "/static/vendor/world-atlas/countries-50m-2.0.2.json";
/// cobe 2.2.0 (MIT) and its land picture, for the globe drawn in dots.
pub const COBE_SCRIPT_PATH: &str = "/static/vendor/cobe/cobe-2.2.0.js";
pub const COBE_LAND_PATH: &str = "/static/vendor/cobe/land.png";
/// A container's console (C5 Task 8): own script, and xterm.js 5.5.0 with
/// its fit add-on 0.10.0 (MIT, npm `@xterm/xterm`, `@xterm/addon-fit`).
pub const CONSOLE_SCRIPT_PATH: &str = "/static/console.js";
/// A machine's engine events following themselves (C5 Task 11).
pub const HOST_SYSTEM_SCRIPT_PATH: &str = "/static/host-system.js";
pub const MACHINE_EVENTS_SCRIPT_PATH: &str = "/static/machine-events.js";
pub const XTERM_SCRIPT_PATH: &str = "/static/vendor/xterm/xterm-5.5.0.js";
pub const XTERM_FIT_SCRIPT_PATH: &str = "/static/vendor/xterm/addon-fit-0.10.0.js";
/// Linked only for a person with "Less motion" on.
pub const CALM_STYLE_PATH: &str = "/static/calm.css";
pub const XTERM_STYLE_PATH: &str = "/static/vendor/xterm/xterm-5.5.0.css";
/// The built-in logo, used until an admin sets their own.
pub const BRAND_ICON_PATH: &str = "/static/brand/logo.svg";
pub const BRAND_FAVICON_PATH: &str = "/static/brand/favicon-32.png";
pub const BRAND_TOUCH_ICON_PATH: &str = "/static/brand/apple-touch-icon.png";

/// The favicon bytes (PNG), also the fallback for `/favicon.ico`.
pub const BRAND_FAVICON: &[u8] = include_bytes!("../../static/brand/favicon-32.png");

struct Asset {
    path: &'static str,
    mime: &'static str,
    bytes: &'static [u8],
}

const ASSETS: &[Asset] = &[
    Asset {
        path: SPRITE_PATH,
        mime: "image/svg+xml",
        bytes: include_bytes!("../../static/icons/ui.svg"),
    },
    Asset {
        path: SHELL_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/shell.js"),
    },
    Asset {
        path: FUTURISM_LIB_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/futurism-lib.js"),
    },
    Asset {
        path: FUTURISM_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/futurism.js"),
    },
    Asset {
        path: ARRIVE_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/arrive.js"),
    },
    Asset {
        path: MOTION_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/motion.js"),
    },
    Asset {
        path: CHART_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/chart.js"),
    },
    Asset {
        path: MACHINE_USAGE_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/machine-usage.js"),
    },
    Asset {
        path: MACHINES_LIVE_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/machines.js"),
    },
    Asset {
        path: UPDATE_RUN_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/update-run.js"),
    },
    Asset {
        path: CHANGES_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/changes.js"),
    },
    Asset {
        path: MONITOR_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/monitor.js"),
    },
    Asset {
        path: NETWORK_DIAGRAM_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/network-diagram.js"),
    },
    Asset {
        path: MACHINE_LOGS_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/machine-logs.js"),
    },
    Asset {
        path: STACK_EDITOR_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/stack-editor.js"),
    },
    Asset {
        path: SIMPLEWEBAUTHN_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/vendor/simplewebauthn/browser-14.2.0.umd.min.js"),
    },
    Asset {
        path: STEPS_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/join-steps.js"),
    },
    Asset {
        path: JOIN_PREVIEW_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/join-preview.js"),
    },
    Asset {
        path: PASSKEYS_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/passkeys.js"),
    },
    Asset {
        path: NETWORK_PANEL_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/network-panel.js"),
    },
    Asset {
        path: ROW_ORDER_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/row-order.js"),
    },
    Asset {
        path: SUBDOMAIN_TICKS_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/subdomain-ticks.js"),
    },
    Asset {
        path: CHAT_SIGNIN_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/chat-signin.js"),
    },
    Asset {
        path: QUIET_HOURS_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/quiet-hours.js"),
    },
    Asset {
        path: IMPORT_KNOWN_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/import-known.js"),
    },
    Asset {
        path: TILE_FORM_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/tile-form.js"),
    },
    Asset {
        path: BADGE_FORM_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/badge-form.js"),
    },
    Asset {
        path: SETTINGS_BAR_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/settings-bar.js"),
    },
    Asset {
        path: NETWORK_GRAPH_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/network-graph.js"),
    },
    Asset {
        path: NETWORK_FLOW_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/network-flow.js"),
    },
    Asset {
        path: NETWORK_FIND_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/network-find.js"),
    },
    Asset {
        path: MAP_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/map.js"),
    },
    Asset {
        path: HOST_SYSTEM_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/host-system.js"),
    },
    Asset {
        path: MACHINE_EVENTS_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/machine-events.js"),
    },
    Asset {
        path: CONSOLE_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/console.js"),
    },
    Asset {
        path: XTERM_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/vendor/xterm/xterm-5.5.0.js"),
    },
    Asset {
        path: XTERM_FIT_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/vendor/xterm/addon-fit-0.10.0.js"),
    },
    Asset {
        path: CALM_STYLE_PATH,
        mime: "text/css; charset=utf-8",
        bytes: include_bytes!("../../static/calm.css"),
    },
    Asset {
        path: XTERM_STYLE_PATH,
        mime: "text/css; charset=utf-8",
        bytes: include_bytes!("../../static/vendor/xterm/xterm-5.5.0.css"),
    },
    Asset {
        path: GLOBE_SCRIPTS[0],
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/vendor/d3/d3-array-3.2.5.min.js"),
    },
    Asset {
        path: GLOBE_SCRIPTS[1],
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/vendor/d3/d3-geo-3.1.2.min.js"),
    },
    Asset {
        path: GLOBE_SCRIPTS[2],
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/vendor/d3/topojson-client-3.1.0.min.js"),
    },
    Asset {
        path: GLOBE_SCRIPTS[3],
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/globe.js"),
    },
    Asset {
        path: WORLD_ATLAS_PATH,
        mime: "application/json",
        bytes: include_bytes!("../../static/vendor/world-atlas/countries-50m-2.0.2.json"),
    },
    Asset {
        path: STREAMS_SCRIPTS[3],
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/streams.js"),
    },
    Asset {
        path: STATES_PATH,
        mime: "application/json",
        bytes: include_bytes!("../../static/vendor/natural-earth/states-50m.json"),
    },
    Asset {
        path: COBE_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/vendor/cobe/cobe-2.2.0.js"),
    },
    Asset {
        path: COBE_LAND_PATH,
        mime: "image/png",
        bytes: include_bytes!("../../static/vendor/cobe/land.png"),
    },
    Asset {
        path: LOOK_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/look.js"),
    },
    Asset {
        path: THEME_TEMPLATE_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/theme-template.js"),
    },
    Asset {
        path: BRAND_ICON_PATH,
        mime: "image/svg+xml",
        bytes: include_bytes!("../../static/brand/logo.svg"),
    },
    Asset {
        path: BRAND_FAVICON_PATH,
        mime: "image/png",
        bytes: BRAND_FAVICON,
    },
    Asset {
        path: BRAND_TOUCH_ICON_PATH,
        mime: "image/png",
        bytes: include_bytes!("../../static/brand/apple-touch-icon.png"),
    },
];

/// The globe's libraries and map (about 800 KB) carry their version in their
/// name, so a browser may keep them; everything else is asked for again.
fn cache_rule(path: &str) -> &'static str {
    let versioned = path == WORLD_ATLAS_PATH
        || path == COBE_SCRIPT_PATH
        || path == STATES_PATH
        || path.starts_with("/static/vendor/d3/");
    if versioned {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

/// Serves one of the baked-in files, or "not found".
pub async fn serve(Path(file): Path<String>) -> Response {
    let wanted = format!("/static/{file}");
    match ASSETS.iter().find(|asset| asset.path == wanted) {
        Some(asset) => (
            [
                (CONTENT_TYPE, asset.mime),
                (CACHE_CONTROL, cache_rule(asset.path)),
                (X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            asset.bytes,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn every_asset_is_under_static_and_not_empty() {
        for asset in ASSETS {
            assert!(asset.path.starts_with("/static/"));
            assert!(!asset.bytes.is_empty(), "{} is empty", asset.path);
        }
    }

    #[test]
    fn the_sprite_has_no_scripts() {
        let sprite = std::str::from_utf8(ASSETS[0].bytes).unwrap();
        assert!(!sprite.contains("<script"));
        assert!(sprite.contains("<symbol id=\"house\""));
    }
}
