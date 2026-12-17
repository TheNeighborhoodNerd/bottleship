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
/// The Look page's live accent check (step 24, `static/look.js`).
pub const LOOK_SCRIPT_PATH: &str = "/static/look.js";
/// Passkeys: adding one, signing in and confirming with one (step 39).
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
pub const MACHINES_LIVE_SCRIPT_PATH: &str = "/static/machines.js";
/// Status: live heartbeats, a monitor opening in place, changes said (UI overhaul S2-S6).
pub const MONITOR_SCRIPT_PATH: &str = "/static/monitor.js";
/// The Network page's side panel (Network plan, part 4).
pub const NETWORK_PANEL_SCRIPT_PATH: &str = "/static/network-panel.js";
/// The Network page's My diagram: dragging devices.
pub const NETWORK_DIAGRAM_SCRIPT_PATH: &str = "/static/network-diagram.js";
/// Dragging the rows of a settings list into order (2026-12-14).
pub const ROW_ORDER_SCRIPT_PATH: &str = "/static/row-order.js";
/// The settings pages' save bar (#524).
pub const SETTINGS_BAR_SCRIPT_PATH: &str = "/static/settings-bar.js";
/// The Network page's drawn map: layout, zoom, fold, traffic (2026-12-12).
pub const NETWORK_GRAPH_SCRIPT_PATH: &str = "/static/network-graph.js";
/// The visitor map's globe (#517): own script, and cobe 2.2.0 (MIT) with its
/// land picture, both served from here like every other script.
pub const MAP_GLOBE_SCRIPT_PATH: &str = "/static/map-globe.js";
pub const COBE_SCRIPT_PATH: &str = "/static/vendor/cobe/cobe-2.2.0.js";
pub const COBE_LAND_PATH: &str = "/static/vendor/cobe/land.png";
/// A container's console (C5 Task 8): own script, and xterm.js 5.5.0 with
/// its fit add-on 0.10.0 (MIT, npm `@xterm/xterm`, `@xterm/addon-fit`).
pub const CONSOLE_SCRIPT_PATH: &str = "/static/console.js";
/// A machine's engine events following themselves (C5 Task 11).
pub const MACHINE_EVENTS_SCRIPT_PATH: &str = "/static/machine-events.js";
pub const XTERM_SCRIPT_PATH: &str = "/static/vendor/xterm/xterm-5.5.0.js";
pub const XTERM_FIT_SCRIPT_PATH: &str = "/static/vendor/xterm/addon-fit-0.10.0.js";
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
        path: MAP_GLOBE_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/map-globe.js"),
    },
    Asset {
        path: COBE_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/vendor/cobe/cobe-2.2.0.js"),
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
        path: XTERM_STYLE_PATH,
        mime: "text/css; charset=utf-8",
        bytes: include_bytes!("../../static/vendor/xterm/xterm-5.5.0.css"),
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

/// Serves one of the baked-in files, or "not found".
pub async fn serve(Path(file): Path<String>) -> Response {
    let wanted = format!("/static/{file}");
    match ASSETS.iter().find(|asset| asset.path == wanted) {
        Some(asset) => (
            [
                (CONTENT_TYPE, asset.mime),
                (CACHE_CONTROL, "no-cache"),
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

    #[test]
    fn cobe_is_served_from_here_and_loads_nothing_from_a_data_address() {
        // The admin pages' rule is img-src 'self': a data: picture would be
        // blocked, so the land picture is its own file.
        let script = ASSETS
            .iter()
            .find(|asset| asset.path == COBE_SCRIPT_PATH)
            .unwrap();
        let text = std::str::from_utf8(script.bytes).unwrap();
        assert!(
            !text.contains("data:"),
            "cobe must not carry a data: address"
        );
        assert!(text.contains(COBE_LAND_PATH));
        assert!(text.contains("MIT licence"));
        let land = ASSETS
            .iter()
            .find(|asset| asset.path == COBE_LAND_PATH)
            .unwrap();
        assert!(land.bytes.starts_with(b"\x89PNG"));
        // No address of another site in either script (cobe's header names its own project page, https only).
        for asset in ASSETS
            .iter()
            .filter(|a| a.path == MAP_GLOBE_SCRIPT_PATH || a.path == COBE_SCRIPT_PATH)
        {
            let text = std::str::from_utf8(asset.bytes).unwrap();
            assert!(!text.contains("http://"), "{}", asset.path);
            assert!(
                !text.contains("googleapis") && !text.contains("cdn"),
                "{}",
                asset.path
            );
        }
    }
}
