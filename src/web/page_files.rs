//! Serving a page's HTML (#464, 2026-12-03: "every page can be HTML"): at
//! the page's own address (`/p/<name>`), inside the site's menu in a
//! sandboxed frame or full screen, with its files under
//! `/p-files/<secret>/`. Who may see the page is checked where its address
//! is answered (`pages::site_pages`); the files are kept by
//! `crate::sites::pages`.
//!
//! Like the admin's own Home, the HTML runs on Bottleship's own address, so
//! it is **always sandboxed**: the browser treats it as a stranger from
//! nowhere, with no cookies, no storage and no reading Bottleship's pages.
//! Unlike the own Home, it loads nothing from outside: only its own files
//! (and `data:` and `blob:` addresses it makes itself). That is the
//! "outside files" rule, off unless the admin allows an address.

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::content::PageInfo;
use crate::web::Context;
use crate::web::pages::common::{PAGE_FILES_PREFIX, redirect, server_error};
use crate::web::text::Text;

/// Marks an answer as a page's HTML shown full screen, so the safety
/// headers give it [`PAGE_HTML_CONTENT_POLICY`] instead of Bottleship's own
/// rule. Everything under `/p-files/` gets that rule by its path alone.
#[derive(Debug, Clone, Copy)]
pub struct PageHtml;

/// The content rule for a page's HTML and its files.
///
/// `sandbox` without `allow-same-origin`: see `own_home`. Files only from
/// the page's own address (its own upload), inline scripts and styles
/// allowed, forms may go to the page's address or any `https:` service.
/// Only Bottleship itself may frame it (a page shown inside the site's
/// menu).
pub const PAGE_HTML_CONTENT_POLICY: &str = concat!(
    "sandbox allow-scripts allow-forms allow-popups allow-top-navigation-by-user-activation; ",
    "default-src 'self' data: blob:; ",
    "script-src 'self' 'unsafe-inline' 'unsafe-eval' blob:; ",
    "style-src 'self' 'unsafe-inline'; ",
    "object-src 'none'; ",
    "base-uri 'self'; ",
    "form-action 'self' https:; ",
    "frame-ancestors 'self'"
);

/// The `sandbox` a page's frame gets, matching [`PAGE_HTML_CONTENT_POLICY`]
/// (the browser applies both).
pub const FRAME_SANDBOX: &str =
    "allow-scripts allow-forms allow-popups allow-top-navigation-by-user-activation";

/// Where a version's files are served.
pub fn files_url(secret: &str) -> String {
    [PAGE_FILES_PREFIX, secret, "/"].concat()
}

fn mark(mut response: Response) -> Response {
    response.extensions_mut().insert(PageHtml);
    response
}

fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        "Not found",
    )
        .into_response()
}

/// The secret folder of `found`'s live HTML, when it shows HTML and has
/// some.
pub async fn live_secret(
    context: &Context,
    found: &PageInfo,
) -> Result<Option<String>, crate::auth::AuthError> {
    if !found.html {
        return Ok(None);
    }
    context.state.sites().page_html_secret(found.id.get()).await
}

/// A page's HTML full screen, the HTML alone at the page's address,
/// sandboxed. `None` when it has gone meanwhile (draw the text instead).
/// Where the page behind `secret` wants Bottleship's sign-in box, when its
/// HTML holds `<bottleship-sign-in>` (#461). A page too big to read, or
/// one that can't be read, shows no box.
pub async fn sign_in_place(
    context: &Context,
    secret: &str,
) -> Option<crate::home::templates::BoxPlace> {
    let found = context
        .state
        .sites()
        .page_find(secret.to_string(), String::new())
        .await
        .ok()??;
    let crate::sites::Found::File(file) = found else {
        return None;
    };
    if file.size > MAX_BASED_BYTES {
        return None;
    }
    let bytes = match &file.body {
        crate::sites::FileBody::Stored(data) => data.clone(),
        crate::sites::FileBody::OnDisk(path) => tokio::fs::read(path).await.ok()?,
    };
    crate::home::templates::sign_in_box(&String::from_utf8_lossy(&bytes))
}

/// An own HTML page with its `<bottleship-block>` tags filled in (only
/// tables open to everyone are drawn), or the same bytes when it has none or
/// isn't text.
async fn with_tables(state: &crate::web::AppState, bytes: Vec<u8>) -> Vec<u8> {
    let Ok(html) = std::str::from_utf8(&bytes) else {
        return bytes;
    };
    if !html.to_ascii_lowercase().contains("<bottleship-block") {
        return bytes;
    }
    crate::web::hosted::fill_table_tags(state, html, &crate::access::Viewer::Anonymous, None)
        .await
        .into_bytes()
}

pub async fn full_screen(context: &Context, secret: &str) -> Option<Response> {
    let found = match context
        .state
        .sites()
        .page_find(secret.to_string(), String::new())
        .await
    {
        Err(error) => return Some(server_error(error)),
        Ok(found) => found,
    };
    let Some(crate::sites::Found::File(file)) = found else {
        return None;
    };
    let base = format!("<base href=\"{}\">", files_url(secret));
    let bytes = if file.size <= MAX_BASED_BYTES {
        match &file.body {
            crate::sites::FileBody::Stored(data) => Some(data.clone()),
            crate::sites::FileBody::OnDisk(path) => match tokio::fs::read(path).await {
                Ok(data) => Some(data),
                Err(error) => return Some(server_error(crate::auth::AuthError::Files(error))),
            },
        }
    } else {
        None
    };
    // The page's table tags are filled here too, as in its other files.
    let bytes = match bytes {
        Some(bytes) => Some(with_tables(&context.state, bytes).await),
        None => None,
    };
    let response = match bytes {
        Some(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            with_base_line(bytes, base.as_bytes()),
        )
            .into_response(),
        None => {
            crate::web::hosted::file_answer(StatusCode::OK, &file, &axum::http::HeaderMap::new())
                .await
        }
    };
    let allowed = match context
        .state
        .sites()
        .allowed_for_secret(secret.to_string())
        .await
    {
        Err(error) => return Some(server_error(error)),
        Ok(allowed) => allowed,
    };
    let response = with_click_to_load(response, &allowed).await;
    let mut response = with_allowed(mark(response), &allowed);
    // Who may see this page depends on who is asking: never keep a copy.
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Some(response)
}

/// `GET /p-files/<secret>/…`: a file of a page's live HTML. Anyone who has
/// the secret gets it (the page's own requests come from its sandbox and
/// carry no cookie); only a page that passed its access check hands the
/// secret out, and it changes whenever the page is saved. Always sandboxed
/// (the safety headers give everything under `/p-files/` the sandbox by its
/// path).
pub async fn files(
    context: Context,
    uri: axum::http::Uri,
    headers: axum::http::HeaderMap,
) -> Response {
    use crate::sites::Found;

    let rest = uri
        .path()
        .strip_prefix(PAGE_FILES_PREFIX)
        .unwrap_or_default();
    let Some((secret, raw)) = rest.split_once('/') else {
        return mark(not_found());
    };
    let secret = secret.to_string();
    if secret.len() != 32
        || !secret
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return mark(not_found());
    }
    let Some(path) = crate::web::hosted::decoded_path(&["/", raw].concat()) else {
        return mark(not_found());
    };
    // Opened on its own with a referrer that names a place (a code may be
    // in it): sent on once without it. The page's own requests from its
    // sandbox, and a framed page's frame, carry none.
    if let Some(cleared) = clear_referrer(&context) {
        return mark(cleared);
    }
    // Bottleship's own pages only ever load these as a frame (a page shown
    // inside the site's menu). Anything else asked for from Bottleship
    // itself (a script or a stylesheet, if text ever slipped past escaping)
    // is refused, so it can never run as Bottleship. The page's own
    // requests come from its sandbox, so they are never `same-origin`.
    let same_origin = headers
        .get("sec-fetch-site")
        .is_some_and(|site| site.as_bytes() == b"same-origin");
    let as_page = headers
        .get("sec-fetch-dest")
        .is_some_and(|dest| matches!(dest.as_bytes(), b"iframe" | b"document"));
    if same_origin && !as_page {
        return mark(not_found());
    }
    let found = match context.state.sites().page_find(secret.clone(), path).await {
        Err(error) => return server_error(error),
        Ok(found) => found,
    };
    let mut response = match found {
        None | Some(Found::Missing(_)) => not_found(),
        Some(Found::Folder) => redirect(&format!(
            "{}{}/",
            files_url(&secret),
            raw.trim_start_matches('/')
        )),
        Some(Found::File(file)) => {
            match crate::web::hosted::with_table_tags(&context.state, &file, uri.query()).await {
                Some(filled) => filled,
                None => crate::web::hosted::file_answer(StatusCode::OK, &file, &headers).await,
            }
        }
    };
    // As for the own Home's files (#140): the page's own requests come from
    // its sandbox as `Origin: null`; fonts and module scripts need this.
    if headers
        .get(header::ORIGIN)
        .is_some_and(|origin| origin.as_bytes() == b"null")
    {
        response.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("null"),
        );
    }
    response
        .headers_mut()
        .insert(header::VARY, HeaderValue::from_static("Origin"));
    match context.state.sites().allowed_for_secret(secret).await {
        Err(error) => server_error(error),
        Ok(allowed) => {
            let response = with_click_to_load(response, &allowed).await;
            with_allowed(mark(response), &allowed)
        }
    }
}

/// The largest HTML answer given "click to load" placeholders; a bigger one
/// is not sent (an error), so no embed is let through unchanged.
const MAX_PLACEHOLDER_BYTES: usize = 8 * 1024 * 1024;

/// "Click to load" (#464): an HTML answer from a place with `allowed`
/// outside sites gets a placeholder in each of their embeds (see
/// `crate::sites::outside::click_to_load`). Anything else is sent as it is.
pub async fn with_click_to_load(response: Response, allowed: &[String]) -> Response {
    let is_html = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|kind| kind.to_str().ok())
        .is_some_and(|kind| kind.starts_with("text/html"));
    if allowed.is_empty() || !is_html || response.status() != StatusCode::OK {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, MAX_PLACEHOLDER_BYTES).await else {
        return server_error(crate::auth::AuthError::Interrupted);
    };
    let ui = crate::web::ui::Ui::current();
    let (load, note) = (ui.t(Text::EmbedLoad), ui.t(Text::EmbedNote));
    let allowed = allowed.to_vec();
    // Reading a page takes a while for a big one: not on the thread that
    // answers everyone else.
    let read = tokio::task::spawn_blocking(move || {
        let words = crate::sites::outside::EmbedWords {
            load: &load,
            note: &note,
        };
        let changed = match std::str::from_utf8(&bytes) {
            Ok(html) => crate::sites::outside::click_to_load(html, &allowed, &words),
            Err(_) => Ok(None),
        };
        (changed, bytes)
    })
    .await;
    let Ok((changed, bytes)) = read else {
        return server_error(crate::auth::AuthError::Interrupted);
    };
    // A page too tangled to be read, with a frame in it: not sent.
    let Ok(changed) = changed else {
        return server_error(crate::auth::AuthError::Interrupted);
    };
    let body = match changed {
        Some(html) => {
            parts.headers.remove(header::CONTENT_LENGTH);
            parts.headers.remove(header::ETAG);
            parts.headers.remove(header::LAST_MODIFIED);
            axum::body::Body::from(html)
        }
        None => axum::body::Body::from(bytes),
    };
    Response::from_parts(parts, body)
}

/// [`PAGE_HTML_CONTENT_POLICY`] with the outside sites allowed for the page
/// (#464); the fixed rule when there are none.
fn with_allowed(response: Response, allowed: &[String]) -> Response {
    if allowed.is_empty() {
        return response;
    }
    let policy = crate::sites::allowed::content_policy(Some(FRAME_SANDBOX), allowed, "'self'");
    crate::web::with_sandboxed_policy(response, &policy)
}

/// The largest full-screen page that gets the `<base>` line added; a
/// bigger one is sent as it is.
const MAX_BASED_BYTES: u64 = 8 * 1024 * 1024;

/// Puts the `<base>` `line` straight after the page's `<head>` tag; with no
/// head, after its `<html>` tag; with neither, after its `<!doctype>` (so
/// the page doesn't drop into the browsers' old "quirks" layout), or at the
/// very start. Ours comes first, so it is the one the browser uses. Tags
/// inside `<!-- comments -->` don't count.
fn with_base_line(page: Vec<u8>, line: &[u8]) -> Vec<u8> {
    let lower = page.to_ascii_lowercase();
    let insert_at = after_tag(&lower, b"<head")
        .or_else(|| after_tag(&lower, b"<html"))
        .or_else(|| after_tag(&lower, b"<!doctype"))
        .unwrap_or(0);
    let mut out = Vec::with_capacity(page.len() + line.len());
    out.extend_from_slice(&page[..insert_at]);
    out.extend_from_slice(line);
    out.extend_from_slice(&page[insert_at..]);
    out
}

/// Where the first `name` tag (`<head`, never `<header`) outside a comment
/// ends: just after its `>`.
fn after_tag(lower: &[u8], name: &[u8]) -> Option<usize> {
    let mut at = 0;
    while at < lower.len() {
        let rest = &lower[at..];
        let tag = find(rest, name).map(|found| at + found);
        let comment = find(rest, b"<!--").map(|found| at + found);
        match (tag, comment) {
            (None, _) => return None,
            (Some(tag), Some(comment)) if comment < tag => {
                // Skip the whole comment.
                let end = find(&lower[comment + 4..], b"-->")?;
                at = comment + 4 + end + 3;
            }
            (Some(tag), _) => {
                let after = tag + name.len();
                match lower.get(after) {
                    Some(b'>') => return Some(after + 1),
                    Some(byte) if byte.is_ascii_whitespace() => {
                        return find(&lower[after..], b">").map(|end| after + end + 1);
                    }
                    _ => at = after,
                }
            }
        }
    }
    None
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// A full-screen page must never learn the address someone came from: a
/// reset or invite code may be in it, and the page's script can read
/// `document.referrer`. When the browser said where it came from (a path
/// or `?` part, not just the address), send it on to the same address once
/// with "no referrer", which clears it. Bottleship's pages with codes
/// already pass on only their address (`strict-origin`); this is the second
/// guard. (A framed page's frame has `referrerpolicy="no-referrer"`.)
pub fn clear_referrer(context: &Context) -> Option<Response> {
    let referrer = context.referrer.as_deref()?;
    let after_scheme = referrer
        .split_once("://")
        .map_or(referrer, |(_, rest)| rest);
    let place = after_scheme
        .find('/')
        .map_or("", |slash| &after_scheme[slash..]);
    if place.is_empty() || place == "/" {
        return None;
    }
    let mut response = crate::web::pages::common::redirect(&context.here);
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        axum::http::HeaderValue::from_static("no-referrer"),
    );
    Some(response)
}

/// `GET /home-backdrops/<1 to 6>` (#461): a Home backdrop, fetched from the
/// admin's ticked Jellyfin and Plex libraries and kept by Bottleship. Open
/// to everyone: the Sign in template shows them to visitors.
pub async fn backdrop(
    axum::extract::Path(slot): axum::extract::Path<String>,
    context: Context,
) -> Response {
    let Some(slot) = slot
        .parse::<i64>()
        .ok()
        .filter(|slot| (1..=crate::home::backdrops::SLOTS as i64).contains(slot))
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let site = crate::web::ui::Ui::chosen_site();
    match context
        .state
        .db
        .read(move |db| crate::home::backdrops::stored(db, site, slot))
        .await
    {
        Ok(Some((kind, bytes))) => (
            [
                (header::CONTENT_TYPE, kind),
                // Changed once a day: an hour's copy is fine.
                (header::CACHE_CONTROL, "public, max-age=3600".to_string()),
            ],
            bytes,
        )
            .into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn based(page: &str) -> String {
        String::from_utf8(with_base_line(
            page.as_bytes().to_vec(),
            b"<base href=\"/p-files/x/\">",
        ))
        .unwrap_or_default()
    }

    #[test]
    fn the_base_line_goes_straight_after_the_head_tag() {
        assert_eq!(
            based("<html><HEAD><title>x</title></head>"),
            "<html><HEAD><base href=\"/p-files/x/\"><title>x</title></head>"
        );
        assert_eq!(
            based("<head lang=\"en\"><title>x</title>"),
            "<head lang=\"en\"><base href=\"/p-files/x/\"><title>x</title>"
        );
        // `<header>` is not the head.
        assert_eq!(
            based("<header>hi</header>"),
            "<base href=\"/p-files/x/\"><header>hi</header>"
        );
        assert_eq!(based("hello"), "<base href=\"/p-files/x/\">hello");
        // No head: after the doctype and html tag, never before the doctype.
        assert_eq!(
            based("<!DOCTYPE html><html lang=\"en\"><body>hi"),
            "<!DOCTYPE html><html lang=\"en\"><base href=\"/p-files/x/\"><body>hi"
        );
        assert_eq!(
            based("<!doctype html><p>hi"),
            "<!doctype html><base href=\"/p-files/x/\"><p>hi"
        );
        // A head tag inside a comment doesn't count.
        assert_eq!(
            based("<!-- <head> --><head><title>x"),
            "<!-- <head> --><head><base href=\"/p-files/x/\"><title>x"
        );
    }

    #[test]
    fn the_policy_loads_nothing_from_outside() {
        assert!(PAGE_HTML_CONTENT_POLICY.starts_with("sandbox "));
        assert!(!PAGE_HTML_CONTENT_POLICY.contains("allow-same-origin"));
        // Only forms may name an outside address.
        let without_forms = PAGE_HTML_CONTENT_POLICY.replace("form-action 'self' https:", "");
        assert!(!without_forms.contains("https:"));
        assert!(!without_forms.contains('*'));
        assert!(PAGE_HTML_CONTENT_POLICY.contains(FRAME_SANDBOX));
    }
}
