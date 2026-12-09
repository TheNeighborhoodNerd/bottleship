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
/// A container's logs refreshing themselves (step 44c).
pub const MACHINE_LOGS_SCRIPT_PATH: &str = "/static/machine-logs.js";
/// The Network page's side panel (Network plan, part 4).
pub const NETWORK_PANEL_SCRIPT_PATH: &str = "/static/network-panel.js";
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
        path: MACHINE_LOGS_SCRIPT_PATH,
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../../static/machine-logs.js"),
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
}
