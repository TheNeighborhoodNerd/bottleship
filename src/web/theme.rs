//! Themes (roadmap step 9, f39): one look for every page of Bottleship at once.
//!
//! A theme is a set of colours. Bottleship's stylesheet only ever uses colours by
//! name (`var(--text)`), and the chosen theme's small stylesheet says what
//! each name is. The built-in themes are `themes/<key>/theme.json` (see
//! [`crate::theme`]), so a test can check every pair of colours that meet on a
//! page for readable contrast.
//!
//! An admin may also upload their own CSS, which comes after Bottleship's own
//! stylesheet and so can change anything. If it makes Bottleship unusable, any
//! browser can switch it off at [`THEME_OFF_PATH`], and `bottleship theme reset`
//! on the server removes it for everyone.
//!
//! Hosted websites keep their own look: themes are for Bottleship's own pages.

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};

use crate::auth::Look;
use crate::theme::board::Board;
use crate::theme::builtin;
use crate::theme::look::{self, ICONS_ONE, Spec};
use crate::theme::manifest::{Corners, FontChoice, Manifest, Motion};
use crate::theme::template::{self, Pictures, Side};
use crate::web::Context;

/// Where a built-in theme's colours are served (`?name=midnight`).
pub const THEME_PATH: &str = "/static/theme.css";
/// The site's look as CSS variables only (#464), for a page's own HTML to
/// link: `<link rel="stylesheet" href="/theme.css">`.
pub const PAGE_THEME_PATH: &str = "/theme.css";
/// Where the admin's own CSS is served, empty when there is none.
pub const CUSTOM_CSS_PATH: &str = "/static/custom.css";
/// Opening this switches the custom CSS (and any theme but Default) off
/// in this browser, for when a theme has hidden the way to fix it.
pub const THEME_OFF_PATH: &str = "/theme-off";
/// The same as [`THEME_OFF_PATH`], by the name the plugins guide uses: the
/// plain look leaves out plugins' themes and CSS as well as the owner's.
pub const PLUGINS_OFF_PATH: &str = "/plugins-off";
/// Undoes [`THEME_OFF_PATH`].
pub const THEME_ON_PATH: &str = "/theme-on";
/// The cookie [`THEME_OFF_PATH`] sets at home. It holds no secret.
pub const PLAIN_LOOK_COOKIE: &str = "bottleship_plain_look";

/// Its name in each mode: online the `__Host-` form, which only this
/// address over https can set (#142), so another subdomain can't.
pub fn plain_look_cookie_name(exposure: crate::auth::Exposure) -> &'static str {
    match exposure {
        crate::auth::Exposure::HomeNetworkOnly => PLAIN_LOOK_COOKIE,
        crate::auth::Exposure::Online => "__Host-bottleship_plain_look",
    }
}

/// The command that resets the theme on the server.
pub const RESET_COMMAND: &str = "bottleship theme reset";

/// The cookie that switches the theme off in one browser (`on`), or
/// clears it.
pub fn plain_look_cookie(on: bool, exposure: crate::auth::Exposure) -> String {
    let (value, age) = if on { ("1", 31_536_000) } else { ("", 0) };
    let name = plain_look_cookie_name(exposure);
    let secure = match exposure {
        crate::auth::Exposure::HomeNetworkOnly => "",
        crate::auth::Exposure::Online => "; Secure",
    };
    format!("{name}={value}; Path=/; Max-Age={age}; HttpOnly; SameSite=Lax{secure}")
}

/// Kept by one person's browser for an hour.
pub const AN_HOUR: &str = "private, max-age=3600";

/// The biggest custom stylesheet Bottleship takes: 256 KB.
pub const MAX_CUSTOM_CSS_BYTES: usize = 256 * 1024;

/// A manifest's colours as a stylesheet, with nothing on top.
pub fn palette_css(manifest: &Manifest) -> String {
    look::build_plain(manifest)
}

/// The theme `key` names, built-in or an installed package: its manifest and
/// whether it brings its own font. An unknown or broken one is Default.
pub(crate) async fn resolve_theme(context: &Context, key: &str) -> (Manifest, bool) {
    if let Some(built_in) = builtin::get(key) {
        return (built_in.clone(), false);
    }
    let auth = &context.state.auth;
    if template::is_key(key) {
        let found = auth.template(key).await.ok().flatten();
        return (
            found.map_or_else(|| builtin::standard().clone(), |found| found.manifest),
            false,
        );
    }
    if let Ok(Some(found)) = auth.downloaded_theme(key).await {
        return (found.manifest, false);
    }
    let package = match (auth.package_manifest(key).await, auth.packages().await) {
        (Ok(Some(json)), Ok(all)) => Manifest::parse(json.as_bytes()).ok().map(|manifest| {
            (
                manifest,
                all.iter().any(|info| info.key == key && info.has_font),
            )
        }),
        _ => None,
    };
    package.unwrap_or_else(|| (builtin::standard().clone(), false))
}

/// Whether the theme named `key` has a dark set as well as a light one. A
/// theme that can't be read counts as Default, as it is served.
pub async fn has_dark(state: &crate::web::AppState, key: &str) -> bool {
    if let Some(built_in) = builtin::get(key) {
        // A theme with colour sets has no dark side of its own: each set is
        // light or dark, so there is nothing for the person to switch (step
        // 26). Pirate has two sides and no sets, so it switches.
        return built_in.dark.is_some();
    }
    if template::is_key(key) {
        return match state.auth.template(key).await {
            Ok(Some(found)) => found.manifest.dark.is_some(),
            _ => builtin::standard().dark.is_some(),
        };
    }
    if let Ok(Some(dark)) = state.auth.downloaded_has_dark(key).await {
        return dark;
    }
    match state.auth.package_manifest(key).await {
        // A package that can't be read is served as Default (see
        // `resolve_theme`), so it switches like Default.
        Ok(Some(json)) => Manifest::parse(json.as_bytes())
            .ok()
            .filter(|manifest| manifest.key == key)
            .map_or_else(
                || builtin::standard().dark.is_some(),
                |manifest| manifest.dark.is_some(),
            ),
        _ => builtin::standard().dark.is_some(),
    }
}

/// The stylesheet for a look: its theme plus the owner's choices.
async fn look_css(context: &Context, row: &Look) -> String {
    look_with(context, row, look::build).await
}

async fn look_with(context: &Context, row: &Look, build: fn(&Spec<'_>) -> String) -> String {
    let made = if template::is_key(&row.theme) {
        context.state.auth.template(&row.theme).await.ok().flatten()
    } else {
        None
    };
    let pictures = made.as_ref().map(|made| Pictures {
        light: made.light,
        dark: made.dark,
        behind_pages: made.behind_pages,
        dimming: made.dimming,
        version: made.version,
    });
    // A package's drawn pictures are dimmed the same way.
    let [light, dark] = row.package_shades;
    let packaged = light.or(dark).is_some();
    let pictures = pictures.or(packaged.then_some(Pictures {
        light,
        dark: dark.or(light),
        behind_pages: false,
        dimming: 0,
        version: row.version,
    }));
    let downloaded = if made.is_none() && builtin::get(&row.theme).is_none() {
        let found = context.state.auth.downloaded_theme(&row.theme).await;
        found.ok().flatten()
    } else {
        None
    };
    let (manifest, has_own_font) = match (made, &downloaded) {
        (Some(made), _) => (made.manifest, false),
        (None, Some(found)) => (found.manifest.clone(), false),
        (None, None) => resolve_theme(context, &row.theme).await,
    };
    build(&Spec {
        manifest: &manifest,
        accent: row.accent.as_deref(),
        font: row.font.as_deref().and_then(FontChoice::from_key),
        corners: row.corners.as_deref().and_then(Corners::from_key),
        motion: row.motion.as_deref().and_then(Motion::from_key),
        has_own_font,
        background: (row.has_background && !packaged).then_some(row.version),
        version: row.version,
        one_colour_icons: row.icons.as_deref() == Some(ICONS_ONE),
        board: row.board.as_deref().and_then(Board::parse),
        template: pictures,
        downloaded: downloaded.as_ref(),
    })
}

/// `GET /static/theme.css`: the live look (`?v=3` is only there so browsers
/// fetch a new copy after a change). `?name=harbour` is a built-in theme as it
/// is, which the rescue route uses. There is no draft look any more
/// (2026-11-20: a look is applied at once, and Undo puts the last one back).
pub async fn theme_stylesheet(context: Context) -> Response {
    theme_stylesheet_answer(&context).await
}

async fn theme_stylesheet_answer(context: &Context) -> Response {
    if let Some(name) = context.query.get("name") {
        let manifest = builtin::get(name).unwrap_or_else(|| builtin::standard());
        return css_response(palette_css(manifest));
    }
    match context.state.auth.look().await {
        Ok(live) => css_response(look_css(context, &live).await),
        Err(error) => {
            crate::web::log_problem(&error);
            css_response(palette_css(builtin::standard()))
        }
    }
}

/// `GET /theme.css` (#464): the live look's colours, fonts and corners as
/// CSS variables (`--text`, `--background`, `--surface`, `--link`,
/// `--button`, `--font-body`, `--corner-radius` and the rest), for a page's
/// own HTML. A sandboxed page asks from no origin of its own, so anyone may
/// read it: it is what every visitor's browser is sent anyway.
pub async fn page_theme_stylesheet(context: Context) -> Response {
    let css = page_theme_css(&context).await;
    let mut response = css_response(css);
    response.headers_mut().insert(
        axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
        axum::http::HeaderValue::from_static("*"),
    );
    response
}

/// What [`PAGE_THEME_PATH`] serves.
pub async fn page_theme_css(context: &Context) -> String {
    match context.state.auth.look().await {
        Ok(live) => look_with(context, &live, look::variables_only).await,
        Err(error) => {
            crate::web::log_problem(&error);
            look::variables_only(&Spec {
                manifest: builtin::standard(),
                accent: None,
                font: None,
                corners: None,
                motion: None,
                has_own_font: false,
                background: None,
                version: 0,
                one_colour_icons: false,
                board: None,
                template: None,
                downloaded: None,
            })
        }
    }
}

/// `GET /static/custom.css`: the admin's own CSS, or nothing.
pub async fn custom_stylesheet(context: Context) -> Response {
    match context.state.auth.custom_css().await {
        Ok(css) => css_response(css.unwrap_or_default()),
        Err(error) => {
            crate::web::log_problem(&error);
            css_response(String::new())
        }
    }
}

/// Where a plugin's stylesheet is served: `/static/plugins/<key>.css`.
pub const PLUGIN_CSS_PATH: &str = "/static/plugins";

/// `GET /static/plugins/<key>.css`: a switched-on plugin's `style.css`, as a
/// stylesheet of its own (2026-11-17 review: joined into one file, a plugin
/// ending in an open comment or block would swallow the admin's CSS).
pub async fn plugin_stylesheet(
    axum::extract::Path(file): axum::extract::Path<String>,
    context: Context,
) -> Response {
    let Some(key) = file
        .strip_suffix(".css")
        .filter(|key| crate::theme::manifest::is_key(key))
    else {
        return axum::http::StatusCode::NOT_FOUND.into_response();
    };
    match context.state.auth.plugin_css(key).await {
        Ok(Some(css)) => css_response(css),
        Ok(None) => axum::http::StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            crate::web::log_problem(&error);
            axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// `GET /static/fonts/<file>`: a bundled font, or `own.woff2`, the font of
/// the live theme package.
pub async fn font(
    axum::extract::Path(file): axum::extract::Path<String>,
    context: Context,
) -> Response {
    // Browsers fetch fonts with CORS, and a page's own HTML (#464) asks
    // from no origin: the fonts are free for anyone to read anyway.
    let mut response = font_answer(file, context).await;
    response.headers_mut().insert(
        axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
        axum::http::HeaderValue::from_static("*"),
    );
    response
}

async fn font_answer(file: String, context: Context) -> Response {
    const WOFF2: &str = "font/woff2";
    if file == "own.woff2" {
        return match context.state.auth.own_font().await {
            Ok(Some(bytes)) => {
                ([(CONTENT_TYPE, WOFF2), (CACHE_CONTROL, "no-cache")], bytes).into_response()
            }
            Ok(None) => axum::http::StatusCode::NOT_FOUND.into_response(),
            Err(error) => {
                crate::web::log_problem(&error);
                axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        };
    }
    match crate::theme::fonts::bundled(&file) {
        // Fonts never change under the same name: keep them for a year.
        Some(bytes) => (
            [
                (CONTENT_TYPE, WOFF2),
                (CACHE_CONTROL, "public, max-age=31536000, immutable"),
            ],
            bytes,
        )
            .into_response(),
        None => axum::http::StatusCode::NOT_FOUND.into_response(),
    }
}

/// A theme picture's tag: a short hash of its bytes. Pictures are redrawn
/// under the same name (a look batch, 2026-11-26: Gothic's bats), so browsers
/// ask again each time and get "not changed" unless the picture did; a year's
/// "immutable" kept the old bats on screen after an update.
fn picture_tag(bytes: &[u8]) -> String {
    use sha2::Digest;
    let hash = sha2::Sha256::digest(bytes);
    let short = crate::auth::hex(&hash[..12]);
    ["\"", &short, "\""].concat()
}

/// Whether the browser already holds this picture (`If-None-Match`).
fn already_held(headers: &axum::http::HeaderMap, tag: &str) -> bool {
    headers
        .get_all(axum::http::header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        // Weak comparison (RFC 9110 §13.1.2): a proxy that compresses the
        // picture may hand back W/"…".
        .any(|value| value == "*" || value.strip_prefix("W/").unwrap_or(value) == tag)
}

/// `GET /static/skies/<file>`: a built-in theme's sky (Midnight's night
/// sky), checked again on each visit by its tag (see [`picture_tag`]).
pub async fn sky(
    axum::extract::Path(file): axum::extract::Path<String>,
    headers: axum::http::HeaderMap,
) -> Response {
    match builtin::sky_file(&file) {
        Some(bytes) => webp(bytes, &headers),
        None => axum::http::StatusCode::NOT_FOUND.into_response(),
    }
}

/// `GET /static/previews/<theme>/<file>`: a built-in theme's screenshot for
/// the Look page (#469), from the fixed list in `theme::previews`.
pub async fn preview(
    axum::extract::Path((theme, file)): axum::extract::Path<(String, String)>,
    headers: axum::http::HeaderMap,
) -> Response {
    let found = file
        .strip_suffix(".webp")
        .and_then(|name| crate::theme::previews::find(&theme, name));
    match found {
        Some(preview) => webp(preview.bytes, &headers),
        None => axum::http::StatusCode::NOT_FOUND.into_response(),
    }
}

/// A built-in WebP picture, checked again on each visit by its tag.
fn webp(bytes: &'static [u8], headers: &axum::http::HeaderMap) -> Response {
    tagged("image/webp", bytes, headers)
}

/// A file checked again on each visit by its tag (see [`picture_tag`]).
fn tagged(
    content_type: &str,
    bytes: impl AsRef<[u8]> + Into<axum::body::Body>,
    headers: &axum::http::HeaderMap,
) -> Response {
    let tag = picture_tag(bytes.as_ref());
    if already_held(headers, &tag) {
        return (
            axum::http::StatusCode::NOT_MODIFIED,
            [
                (axum::http::header::ETAG, tag),
                (CACHE_CONTROL, "no-cache".to_string()),
            ],
        )
            .into_response();
    }
    (
        [
            (CONTENT_TYPE, content_type.to_string()),
            (CACHE_CONTROL, "no-cache".to_string()),
            (axum::http::header::ETAG, tag),
            (
                axum::http::header::X_CONTENT_TYPE_OPTIONS,
                "nosniff".to_string(),
            ),
        ],
        bytes.into(),
    )
        .into_response()
}

/// `GET /static/scenes/<file>`: a picture from a fun theme's scene (step
/// 26). Only names from the fixed list are served, checked again on each
/// visit by their tag (see [`picture_tag`]), since a picture can be redrawn
/// under its name. They are plain SVG pictures (the tests refuse scripts,
/// event attributes and outside addresses) or a WebP frame sheet (#478), and
/// in case one is opened on its own, the policy lets it run nothing.
pub async fn scene_art(
    axum::extract::Path(file): axum::extract::Path<String>,
    headers: axum::http::HeaderMap,
) -> Response {
    match crate::theme::scene::art(&file) {
        Some(bytes) => scene_picture(&file, bytes, &headers),
        None => axum::http::StatusCode::NOT_FOUND.into_response(),
    }
}

/// `GET /static/art/<file>`: a picture of this site's live theme, when that
/// is a downloaded one (0.0.6). Its CSS names them `url(art/<file>)`.
pub async fn live_art(
    axum::extract::Path(file): axum::extract::Path<String>,
    context: Context,
    headers: axum::http::HeaderMap,
) -> Response {
    match context.state.auth.live_art(&file).await {
        Ok(Some(bytes)) => scene_picture(&file, bytes, &headers),
        Ok(None) => axum::http::StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            crate::web::log_problem(&error);
            axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// `GET /static/themes/<key>/font/<file>` and `/preview/<file>`: a font or a
/// screenshot of a downloaded theme. Checked by their first bytes before
/// they were kept.
pub async fn downloaded_file(
    axum::extract::Path((key, kind, file)): axum::extract::Path<(String, String, String)>,
    context: Context,
    headers: axum::http::HeaderMap,
) -> Response {
    use crate::theme::downloaded::FileKind;
    let (kind, content_type) = match kind.as_str() {
        "font" => (FileKind::Font, "font/woff2"),
        "preview" => (FileKind::Preview, "image/webp"),
        _ => return axum::http::StatusCode::NOT_FOUND.into_response(),
    };
    match context.state.auth.downloaded_file(&key, kind, &file).await {
        Ok(Some(bytes)) => {
            let mut response = tagged(content_type, bytes, &headers);
            if kind == FileKind::Font {
                // As for the bundled fonts: a page's own HTML asks from no origin.
                response.headers_mut().insert(
                    axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
                    axum::http::HeaderValue::from_static("*"),
                );
            }
            response
        }
        Ok(None) => axum::http::StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            crate::web::log_problem(&error);
            axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// A scene's picture, with a policy that lets it run nothing.
fn scene_picture(
    file: &str,
    bytes: impl AsRef<[u8]> + Into<axum::body::Body>,
    headers: &axum::http::HeaderMap,
) -> Response {
    let Some(kind) = crate::theme::scene::art_type(file) else {
        return axum::http::StatusCode::NOT_FOUND.into_response();
    };
    let mut response = tagged(kind, bytes, headers);
    if response.status() == axum::http::StatusCode::OK {
        response.headers_mut().insert(
            axum::http::header::CONTENT_SECURITY_POLICY,
            axum::http::HeaderValue::from_static(
                "default-src 'none'; style-src 'unsafe-inline'; sandbox",
            ),
        );
        // Kept: the usual page policy would drop its sandbox (#142).
        response.extensions_mut().insert(crate::web::OwnPolicy);
    }
    response
}

pub(crate) fn css_response(css: String) -> Response {
    (
        [
            (CONTENT_TYPE, "text/css; charset=utf-8"),
            (CACHE_CONTROL, "no-cache"),
        ],
        css,
    )
        .into_response()
}

/// `GET /site-background`: the look's background picture, for the sign-in
/// screen and public pages. Stored pictures were
/// checked by their first bytes when uploaded (PNG, JPEG or WebP; never
/// SVG), and are sent with that type and `nosniff`. With `?side=light` or
/// `dark`: the live theme template's own picture for that side (0.0.5), or
/// its theme package's (0.0.6).
pub async fn background(context: Context) -> Response {
    let auth = &context.state.auth;
    let asked = match context.query.get("side") {
        Some(side) => match Side::from_key(side) {
            Some(side) => match auth.live_template_picture(side).await {
                Ok(None) => auth.package_picture(side).await,
                found => found,
            },
            None => Ok(None),
        },
        None => auth.background().await,
    };
    match asked {
        Err(_) | Ok(None) => (
            axum::http::StatusCode::NOT_FOUND,
            [(
                axum::http::header::CONTENT_TYPE,
                "text/plain; charset=utf-8",
            )],
            "Not found",
        )
            .into_response(),
        Ok(Some(picture)) => {
            let kind = match picture.content_type.as_str() {
                "image/png" => "image/png",
                "image/jpeg" => "image/jpeg",
                "image/webp" => "image/webp",
                _ => "application/octet-stream",
            };
            (
                [
                    (axum::http::header::CONTENT_TYPE, kind),
                    // The address carries the look's version, so a new
                    // picture has a new address.
                    (axum::http::header::CACHE_CONTROL, "public, max-age=86400"),
                ],
                picture.data,
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn each_stylesheet_names_every_colour_bottleship_uses() {
        let site = include_str!("../../static/bottleship.css");
        for manifest in builtin::all() {
            let css = palette_css(manifest);
            let mut rest = site;
            while let Some(at) = rest.find("var(--") {
                let name_start = at + "var(--".len();
                let end = rest[name_start..].find(')').unwrap() + name_start;
                let name = rest[name_start..end].split(',').next().unwrap();
                // Names the site stylesheet sets for itself (spacing, layers
                // worked out from the theme's colours) need nothing from a theme.
                if site.contains(&format!("--{name}:")) {
                    rest = &rest[end..];
                    continue;
                }
                assert!(
                    css.contains(&format!("--{name}:")),
                    "{} lacks --{name}",
                    manifest.key
                );
                rest = &rest[end..];
            }
        }
    }

    #[test]
    fn a_two_sided_stylesheet_follows_the_device_and_default_has_both_sides() {
        // #478: Default is dark or light grey, by the device or the switch.
        let standard = palette_css(builtin::standard());
        assert!(standard.contains("color-scheme: light dark"));
        assert!(standard.contains("@media (prefers-color-scheme: dark)"));
    }
}
