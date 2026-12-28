//! An app's own favicon (#512): the picture to use when an import finds no
//! icon in the library. Bottleship reads the app's home page for
//! `<link rel="icon">`, then tries `/favicon.ico`, only on the app's own
//! address (never another site), through the same vetted fetch the uptime
//! checks use. What comes back is turned into a PNG or WebP of at most
//! [`MAX_ICON_BYTES`] and kept like an uploaded icon, so Bottleship serves it
//! itself and a page never links to the app.
//!
//! Taken: PNG, WebP, JPEG and SVG (both re-drawn as PNG; an SVG itself is
//! never kept, see [`super::svg`]) and an `.ico` that holds PNG pictures (the
//! usual kind). Not taken: GIF and old bitmap `.ico`.

use std::io::Cursor;

use super::{IconProblem, Icons, MAX_ICON_BYTES, WAIT};
use crate::auth::{AdminSession, AuthError};
use crate::fetch::AppAddress;

/// The biggest page read to look for the icon link.
const MAX_PAGE_BYTES: usize = 128 * 1024;
/// The biggest file fetched before it is turned into an icon (an `.ico` can
/// hold several sizes).
const MAX_FETCHED_BYTES: usize = 512 * 1024;
/// Most places tried for one app.
const MOST_TRIES: usize = 4;
/// A re-drawn JPEG is shrunk to fit in this many pixels each way.
const JPEG_SIDE: u32 = 128;

/// The value of `name="..."` (or `'...'`, or bare) in one tag, `None` if the
/// tag has no such attribute.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(name) {
        let start = from + at;
        from = start + name.len();
        let spaced = start > 0 && lower.as_bytes()[start - 1].is_ascii_whitespace();
        let Some(rest) = tag[from..].trim_start().strip_prefix('=') else {
            continue;
        };
        if !spaced {
            continue;
        }
        let rest = rest.trim_start();
        let quote = rest.chars().next()?;
        if quote == '"' || quote == '\'' {
            let inner = &rest[1..];
            return inner.find(quote).map(|end| inner[..end].to_string());
        }
        return rest
            .split(|c: char| c.is_whitespace() || c == '>')
            .next()
            .map(str::to_string);
    }
    None
}

/// The icon addresses a page names, best first: `rel="icon"` (or
/// `shortcut icon`), then `apple-touch-icon`. Pictures inside the page
/// (`data:`) are left out, as is anything else (`mask-icon`).
pub fn link_hrefs(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut found: Vec<(u8, String)> = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find("<link") {
        let start = from + at;
        let Some(len) = html[start..].find('>') else {
            break;
        };
        from = start + len;
        let tag = &html[start..start + len];
        let rel = attribute(tag, "rel")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let rank = if rel.split_whitespace().any(|word| word == "icon") {
            0
        } else if rel
            .split_whitespace()
            .any(|word| word == "apple-touch-icon")
        {
            1
        } else {
            continue;
        };
        if let Some(href) = attribute(tag, "href") {
            let href = href.trim();
            if !href.is_empty() && !href.starts_with("data:") {
                found.push((rank, href.to_string()));
            }
        }
    }
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, href)| href).collect()
}

/// The path to fetch for an icon address a page gave, on the app's own
/// address only. `None` for another site, a path with `..`, a `//` start or
/// anything that isn't a plain path. A query or `#` is dropped.
pub fn own_path(href: &str, app: &AppAddress) -> Option<String> {
    let (scheme_len, rest) = if let Some(rest) = href.strip_prefix("http://") {
        (7, rest)
    } else if let Some(rest) = href.strip_prefix("https://") {
        (8, rest)
    } else {
        (0, href)
    };
    let path = if scheme_len > 0 {
        let end = rest.find('/').unwrap_or(rest.len());
        let there = AppAddress::parse_connection(&href[..scheme_len + end])?;
        if !there.host.eq_ignore_ascii_case(&app.host) || there.port != app.port {
            return None;
        }
        rest[end..].to_string()
    } else if href.starts_with("//") {
        return None;
    } else if href.starts_with('/') {
        href.to_string()
    } else {
        format!("{}/{}", app.base, href.trim_start_matches("./"))
    };
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let path = if path.is_empty() { "/" } else { path };
    let plain = path.starts_with('/')
        && !path.starts_with("//")
        && !path.chars().any(|c| c.is_control() || c.is_whitespace())
        && !path.split('/').any(|part| part == "..");
    plain.then(|| path.to_string())
}

/// A PNG or WebP of at most [`MAX_ICON_BYTES`] made from what the app sent,
/// or `None` if it can't be one. Re-drawing is CPU work: call it off the
/// request threads.
pub fn to_icon(bytes: &[u8]) -> Option<Vec<u8>> {
    let kept = match crate::content::picture_kind(bytes) {
        Some("image/png" | "image/webp") => bytes.to_vec(),
        Some("image/jpeg") => {
            let drawn = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
                .ok()?
                .thumbnail(JPEG_SIDE, JPEG_SIDE);
            let mut out = Cursor::new(Vec::new());
            drawn.write_to(&mut out, image::ImageFormat::Png).ok()?;
            out.into_inner()
        }
        _ => ico_png(bytes).or_else(|| super::svg::to_png(bytes))?,
    };
    (kept.len() <= MAX_ICON_BYTES).then_some(kept)
}

/// The biggest PNG inside an `.ico` file.
fn ico_png(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.get(..4)? != [0, 0, 1, 0] {
        return None;
    }
    let count = usize::from(u16::from_le_bytes([*bytes.get(4)?, *bytes.get(5)?]));
    let mut best: Option<(u16, &[u8])> = None;
    for index in 0..count.min(32) {
        let entry = bytes.get(6 + index * 16..6 + index * 16 + 16)?;
        let side = if entry[0] == 0 {
            256
        } else {
            u16::from(entry[0])
        };
        let size = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let at = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        let Some(data) = bytes.get(at..at.checked_add(size)?) else {
            continue;
        };
        let is_png = data.starts_with(b"\x89PNG\r\n\x1a\n");
        if is_png && best.is_none_or(|(had, _)| side > had) {
            best = Some((side, data));
        }
    }
    best.map(|(_, data)| data.to_vec())
}

impl Icons {
    /// Fetches the favicon of the app at `address` and keeps it like an
    /// uploaded icon. Gives its number. Only the app's own address is asked
    /// (its home page, the icon its page names, `/favicon.ico`), with the
    /// vetted fetch: this machine's protected ports and Caddy's admin are
    /// refused; the home network is allowed, as it is for the uptime checks.
    pub async fn from_service(
        &self,
        _who: &AdminSession,
        address: &str,
        now: i64,
    ) -> Result<Result<i64, IconProblem>, AuthError> {
        self.service_icon(address, now).await
    }

    pub(super) async fn service_icon(
        &self,
        address: &str,
        now: i64,
    ) -> Result<Result<i64, IconProblem>, AuthError> {
        let Some(app) = AppAddress::parse_connection(address) else {
            return Ok(Err(IconProblem::BadWebsite));
        };
        let mut paths: Vec<String> = Vec::new();
        if let Ok((200, Some(page))) =
            crate::fetch::get_bytes(&app, "/", MAX_PAGE_BYTES, None, WAIT).await
        {
            let page = String::from_utf8_lossy(&page);
            for href in link_hrefs(&page) {
                if let Some(path) = own_path(&href, &app)
                    && !paths.contains(&path)
                {
                    paths.push(path);
                }
            }
        }
        let ico = "/favicon.ico".to_string();
        if !paths.contains(&ico) {
            paths.push(ico);
        }
        // Links are relative to the app's address; the fetch adds its base,
        // so fetch from the host's root.
        let root = AppAddress {
            host: app.host.clone(),
            port: app.port,
            base: String::new(),
            slash: false,
            secure: app.secure,
        };
        for path in paths.into_iter().take(MOST_TRIES) {
            let Ok((200, Some(body))) =
                crate::fetch::get_bytes(&root, &path, MAX_FETCHED_BYTES, None, WAIT).await
            else {
                continue;
            };
            let drawn = tokio::task::spawn_blocking(move || to_icon(&body)).await;
            if let Ok(Some(icon)) = drawn {
                return self.keep_upload(icon, now).await;
            }
        }
        Ok(Err(IconProblem::NoWebsiteIcon))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn app() -> AppAddress {
        AppAddress::parse("http://192.168.1.5:8989/sonarr").unwrap()
    }

    #[test]
    fn the_icon_links_come_best_first_and_other_links_are_left_out() {
        let html = r#"<html><head>
            <link rel="stylesheet" href="/a.css">
            <link rel="apple-touch-icon" href="/touch.png">
            <LINK REL='shortcut icon' HREF='/fav.png?v=3'>
            <link rel="mask-icon" href="/mask.svg">
            <link rel="icon" href="data:image/png;base64,AAAA">
            <link href=/bare.ico rel=icon>"#;
        assert_eq!(
            link_hrefs(html),
            vec!["/fav.png?v=3", "/bare.ico", "/touch.png"]
        );
    }

    #[test]
    fn an_attribute_is_not_found_inside_another_word() {
        assert_eq!(
            attribute(r#"<link data-rel="x" rel="icon">"#, "rel"),
            Some("icon".into())
        );
        assert_eq!(attribute(r#"<link hreflang="en">"#, "href"), None);
    }

    #[test]
    fn only_the_apps_own_address_is_followed() {
        let app = app();
        assert_eq!(
            own_path("/favicon.png?v=2", &app).as_deref(),
            Some("/favicon.png")
        );
        assert_eq!(
            own_path("icons/a.png", &app).as_deref(),
            Some("/sonarr/icons/a.png")
        );
        assert_eq!(
            own_path("http://192.168.1.5:8989/x.png", &app).as_deref(),
            Some("/x.png")
        );
        for refused in [
            "http://evil.example/x.png",
            "http://192.168.1.5:9999/x.png",
            "//evil.example/x.png",
            "/../etc/passwd",
            "/a b.png",
        ] {
            assert_eq!(own_path(refused, &app), None, "{refused}");
        }
    }

    fn ico_with(png: &[u8], side: u8) -> Vec<u8> {
        let mut file = vec![0, 0, 1, 0, 1, 0];
        file.extend([side, side, 0, 0, 1, 0, 32, 0]);
        file.extend((png.len() as u32).to_le_bytes());
        file.extend(22u32.to_le_bytes());
        file.extend(png);
        file
    }

    #[test]
    fn a_png_inside_an_ico_is_taken_and_other_things_are_not() {
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        assert_eq!(to_icon(&png), Some(png.clone()));
        assert_eq!(to_icon(&ico_with(&png, 32)), Some(png));
        assert_eq!(to_icon(b"<svg></svg>"), None);
        // An old bitmap .ico has no PNG in it.
        assert_eq!(to_icon(&ico_with(b"BM....", 16)), None);
        // An entry that points past the end of the file.
        let mut broken = ico_with(b"\x89PNG\r\n\x1a\n", 16);
        broken.truncate(26);
        assert_eq!(to_icon(&broken), None);
        // Too big to keep.
        let mut big = b"\x89PNG\r\n\x1a\n".to_vec();
        big.resize(MAX_ICON_BYTES + 1, 0);
        assert_eq!(to_icon(&big), None);
    }

    /// A small web server on this machine that answers each path from `files`
    /// and counts the paths asked.
    async fn serve(
        files: Vec<(&'static str, &'static str, Vec<u8>)>,
    ) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = std::sync::Arc::clone(&asked);
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                let mut buffer = vec![0; 4096];
                let got = stream.read(&mut buffer).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buffer[..got]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                seen.lock().unwrap().push(path.clone());
                let (status, kind, body) = files.iter().find(|(at, _, _)| *at == path).map_or(
                    ("404 Not Found", "text/plain", Vec::new()),
                    |(_, kind, body)| ("200 OK", *kind, body.clone()),
                );
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            }
        });
        (port, asked)
    }

    async fn kept_count(icons: &Icons) -> i64 {
        icons
            .db
            .read(|db| db.query_row("SELECT COUNT(*) FROM icons", [], |row| row.get(0)))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn an_app_gives_the_icon_its_page_names_and_nothing_else_is_asked() {
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        let page = br#"<link rel="icon" href="/img/app.png?v=2"><link rel="icon" href="http://evil.example/x.png">"#;
        let (port, asked) = serve(vec![
            ("/", "text/html", page.to_vec()),
            ("/img/app.png", "image/png", png),
        ])
        .await;
        let (icons, _dir) = super::super::tests::icons_with(|_| None).await;
        let admin = super::super::tests::admin_of(&icons).await;
        let got = icons
            .from_service(&admin, &format!("http://127.0.0.1:{port}"), 5)
            .await
            .unwrap();
        assert!(got.is_ok(), "{got:?}");
        assert_eq!(kept_count(&icons).await, 1);
        // Only this app was asked: its page, then the picture its page named.
        assert_eq!(*asked.lock().unwrap(), ["/", "/img/app.png"]);
    }

    #[tokio::test]
    async fn an_svg_favicon_is_kept_as_a_png_only() {
        let page = br#"<link rel="icon" type="image/svg+xml" href="/icon.svg">"#;
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><script>alert(1)</script><circle cx="4" cy="4" r="4" fill="#123456"/></svg>"##;
        let (port, _) = serve(vec![
            ("/", "text/html", page.to_vec()),
            ("/icon.svg", "image/svg+xml", svg.to_vec()),
        ])
        .await;
        let (icons, _dir) = super::super::tests::icons_with(|_| None).await;
        let admin = super::super::tests::admin_of(&icons).await;
        let id = icons
            .from_service(&admin, &format!("http://127.0.0.1:{port}"), 5)
            .await
            .unwrap()
            .unwrap();
        let kept = icons
            .stored("upload", &id.to_string())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(kept.content_type, "image/png");
        assert!(kept.data.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(!String::from_utf8_lossy(&kept.data).contains("script"));
    }

    #[tokio::test]
    async fn an_app_without_a_page_link_gives_its_favicon_ico_or_nothing() {
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        let (with, _) = serve(vec![("/favicon.ico", "image/x-icon", ico_with(&png, 32))]).await;
        let (without, asked) = serve(vec![("/", "text/html", b"<p>hi</p>".to_vec())]).await;
        let (icons, _dir) = super::super::tests::icons_with(|_| None).await;
        let admin = super::super::tests::admin_of(&icons).await;
        let got = icons
            .from_service(&admin, &format!("http://127.0.0.1:{with}"), 5)
            .await
            .unwrap();
        assert!(got.is_ok(), "{got:?}");
        let none = icons
            .from_service(&admin, &format!("http://127.0.0.1:{without}"), 5)
            .await
            .unwrap();
        assert_eq!(none, Err(IconProblem::NoWebsiteIcon));
        assert_eq!(kept_count(&icons).await, 1);
        assert_eq!(*asked.lock().unwrap(), ["/", "/favicon.ico"]);
    }
}
