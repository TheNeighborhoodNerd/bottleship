//! Pictures on board items' lines (widget faces, part 4; plan:
//! an unpublished planning note, "Part 4 in detail").
//!
//! A line may carry the path of a picture on the app it came from (a poster
//! on Jellyfin or Plex). The path stays on the server: pages name a picture
//! only by [`key`], and Bottleship fetches it from the line's own connection
//! when a visitor who may see the item asks.

use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use image::{ImageFormat, ImageReader, Limits};

/// The longest path kept.
pub const MAX_PATH_BYTES: usize = 512;

/// The most bytes a picture may have.
pub const MAX_PICTURE_BYTES: usize = 512 * 1024;

/// Whether `path` is a plain path on the app's own address, and nothing
/// else is ever fetched. Before any `?`: letters, digits, `/-_.~:` and `%`
/// codes that aren't `/`, `.`, `\`, `%`, `?`, `#` or a control character;
/// no empty, `.` or `..` segment after the first `/`. After it: letters,
/// digits, `-_.~=&:,` and `%` codes that aren't `%` or a control character.
/// At most [`MAX_PATH_BYTES`].
pub fn path_ok(path: &str) -> bool {
    let (place, query) = path.split_once('?').unwrap_or((path, ""));
    let codes_ok = |text: &str, refused: &[u8], plain: &dyn Fn(u8) -> bool| {
        let bytes = text.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            let byte = bytes[at];
            if byte == b'%' {
                let code = text
                    .get(at + 1..at + 3)
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok());
                match code {
                    Some(code) if code >= 0x20 && code != 0x7f && !refused.contains(&code) => {
                        at += 3;
                        continue;
                    }
                    _ => return false,
                }
            }
            if !plain(byte) {
                return false;
            }
            at += 1;
        }
        true
    };
    path.len() <= MAX_PATH_BYTES
        && place.starts_with('/')
        && place
            .split('/')
            .skip(1)
            .all(|segment| !matches!(segment, "" | "." | ".."))
        && codes_ok(place, b"/.\\%?#", &|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~' | b':')
        })
        && codes_ok(query, b"%", &|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'=' | b'&' | b':' | b',')
        })
}

/// The secret page keys are made with, new at each start: a key can't be
/// worked out from a path someone guessed (review, 2026-11-30).
static KEY_SECRET: LazyLock<[u8; 32]> = LazyLock::new(|| {
    let mut bytes = [0u8; 32];
    // Without the system's randomness, keys are still unguessable enough
    // in practice only if something varies; the time of starting does.
    if getrandom::fill(&mut bytes).is_err() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        bytes[..16].copy_from_slice(&now.to_le_bytes());
    }
    bytes
});

/// The picture's name on pages: 16 hex digits of an HMAC-SHA-256 of the
/// connection, its address and the path, so two servers' same path are two
/// pictures. The path itself never leaves the server.
pub fn key(connection: i64, address: &str, path: &str) -> String {
    let Ok(mut mac) = Hmac::<sha2::Sha256>::new_from_slice(&*KEY_SECRET) else {
        return String::new();
    };
    mac.update(&connection.to_le_bytes());
    mac.update(address.as_bytes());
    mac.update(&[0]);
    mac.update(path.as_bytes());
    crate::auth::hex(&mac.finalize().into_bytes()[..8])
}

/// Where a picture is served on a board: its board, its item and its key.
pub fn address(dashboard: i64, tile: i64, key: &str) -> String {
    format!(
        "{}?id={dashboard}&tile={tile}&p={key}",
        crate::web::pages::common::LINE_PICTURE
    )
}

/// How browsers may keep a picture: only their own copy, for ten minutes
/// (who may see it depends on the visitor).
pub const CACHE_CONTROL: &str = "private, max-age=600";

/// Whether `text` could be a [`key`]: 16 small hex digits.
pub fn key_ok(text: &str) -> bool {
    text.len() == 16
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The most pixels a picture may have on a side.
pub const MAX_SIDE: u32 = 4096;

/// The most memory reading one picture's header may take.
const MAX_HEADER_MEMORY: u64 = 4 * 1024 * 1024;

/// The picture's type, judged by its bytes only (never by what the app
/// says): JPEG, PNG or WebP, and only when its header can be read and it is
/// at most [`MAX_SIDE`] a side. Anything else, SVG and GIF included, is
/// `None`.
pub fn kind_of(bytes: &[u8]) -> Option<&'static str> {
    let kind = crate::content::picture_kind(bytes)?;
    let format = match kind {
        "image/jpeg" => ImageFormat::Jpeg,
        "image/png" => ImageFormat::Png,
        "image/webp" => ImageFormat::WebP,
        _ => return None,
    };
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_HEADER_MEMORY);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    // The header only: the picture itself is never decoded here.
    let (width, height) = reader.into_dimensions().ok()?;
    (width >= 1 && height >= 1 && width <= MAX_SIDE && height <= MAX_SIDE).then_some(kind)
}

/// How long a kept picture is used.
const KEEP_FOR: i64 = 3600;
/// The most picture bytes kept in memory at once.
const MAX_KEPT_BYTES: usize = 32 * 1024 * 1024;
/// The most new pictures one read of one connection fetches.
pub const NEW_PER_READ: usize = 12;
/// How long one picture may take.
const WAIT: Duration = Duration::from_secs(5);
/// How long all of one read's new pictures may take together.
const WAIT_ALL: Duration = Duration::from_secs(10);
/// How long a picture that failed isn't asked for again.
const FAILED_FOR: i64 = 300;
/// The most pictures (and failures) remembered at once.
const MAX_ENTRIES: usize = 2000;

/// Which picture: the connection, its address when fetched (so one pointed
/// at another server never shows the old one's), and the path.
pub type Place = (i64, String, String);

struct Kept {
    kind: &'static str,
    bytes: Vec<u8>,
    at: i64,
}

#[derive(Default)]
struct Store {
    kept: HashMap<Place, Kept>,
    /// Oldest first, for making room.
    order: VecDeque<Place>,
    bytes: usize,
    /// Pictures that couldn't be fetched, and when.
    failed: HashMap<Place, i64>,
}

impl Store {
    /// Forgets what is out of date, then the oldest, until `bytes` more and
    /// one more entry fit.
    fn make_room(&mut self, bytes: usize, now: i64) {
        let stale: Vec<Place> = self
            .kept
            .iter()
            .filter(|(_, kept)| now - kept.at >= KEEP_FOR)
            .map(|(place, _)| place.clone())
            .collect();
        for place in stale {
            self.forget(&place);
        }
        self.failed.retain(|_, at| now - *at < FAILED_FOR);
        while self.bytes + bytes > MAX_KEPT_BYTES || self.kept.len() >= MAX_ENTRIES {
            let Some(oldest) = self.order.front().cloned() else {
                break;
            };
            self.forget(&oldest);
        }
        if self.failed.len() >= MAX_ENTRIES {
            self.failed.clear();
        }
    }

    fn forget(&mut self, place: &Place) {
        if let Some(gone) = self.kept.remove(place) {
            self.bytes -= gone.bytes.len();
        }
        self.order.retain(|other| other != place);
    }
}

/// Pictures in memory only, never on disk.
static STORE: LazyLock<Mutex<Store>> = LazyLock::new(|| Mutex::new(Store::default()));

fn with_store<T>(work: impl FnOnce(&mut Store) -> T) -> T {
    let mut store = STORE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    work(&mut store)
}

/// The kept picture at `place`, while it is fresh.
pub fn kept(
    connection: i64,
    address: &str,
    path: &str,
    now: i64,
) -> Option<(&'static str, Vec<u8>)> {
    let place = (connection, address.to_string(), path.to_string());
    with_store(|store| {
        store
            .kept
            .get(&place)
            .filter(|kept| now - kept.at < KEEP_FOR)
            .map(|kept| (kept.kind, kept.bytes.clone()))
    })
}

/// Keeps a fetched picture (in memory only).
pub fn keep(place: Place, kind: &'static str, bytes: Vec<u8>, now: i64) {
    with_store(|store| {
        store.forget(&place);
        store.failed.remove(&place);
        store.make_room(bytes.len(), now);
        store.bytes += bytes.len();
        store.order.push_back(place.clone());
        store.kept.insert(
            place,
            Kept {
                kind,
                bytes,
                at: now,
            },
        );
    });
}

/// Fetches the pictures of `lines` not kept yet (at most [`NEW_PER_READ`]),
/// from the connection the lines were just read from, signed in the same
/// way. Called while reading, never because someone looked at a board.
pub async fn fetch_new(
    connection: i64,
    target: &crate::widgets::apps::Target,
    address: &str,
    headers: &[(&str, &str)],
    lines: &[crate::widgets::Line],
    now: i64,
) {
    // What to ask for: not kept, not failed lately, each once, at most
    // [`NEW_PER_READ`].
    let mut wanted: Vec<&str> = Vec::new();
    for path in lines.iter().filter_map(|line| line.picture.as_deref()) {
        if wanted.len() >= NEW_PER_READ {
            break;
        }
        let place = (connection, address.to_string(), path.to_string());
        let skip = !path_ok(path)
            || wanted.contains(&path)
            || with_store(|store| {
                store
                    .kept
                    .get(&place)
                    .is_some_and(|kept| now - kept.at < KEEP_FOR)
                    || store
                        .failed
                        .get(&place)
                        .is_some_and(|at| now - *at < FAILED_FOR)
            });
        if !skip {
            wanted.push(path);
        }
    }
    let mut with_accept: Vec<(&str, &str)> = headers.to_vec();
    with_accept.push(("Accept", "image/webp,image/jpeg,image/png"));
    let fetch_all = async {
        for path in wanted {
            let got = crate::fetch::download(
                &target.address,
                path,
                &with_accept,
                MAX_PICTURE_BYTES,
                target.trusted.as_deref(),
                WAIT,
            )
            .await;
            let place = (connection, address.to_string(), path.to_string());
            // Only a whole 200 that is a picture; a redirect is never followed.
            match got {
                Ok(crate::fetch::Downloaded {
                    status: 200,
                    body: Some(bytes),
                    ..
                }) if kind_of(&bytes).is_some() => {
                    if let Some(kind) = kind_of(&bytes) {
                        keep(place, kind, bytes, now);
                    }
                }
                // Not asked again for a while: one broken poster mustn't
                // slow every read.
                _ => with_store(|store| {
                    store.make_room(0, now);
                    store.failed.insert(place, now);
                }),
            }
        }
    };
    // A slow app holds up the read only so long; the rest wait for the next.
    let _ = tokio::time::timeout(WAIT_ALL, fetch_all).await;
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_a_plain_path_on_the_app_is_kept() {
        for good in [
            "/Items/abc123/Images/Primary?fillHeight=180&quality=80",
            "/photo/:/transcode?width=120&height=180&url=%2Flibrary%2Fmetadata%2F5%2Fthumb",
            "/library/metadata/5/thumb/1700000000",
        ] {
            assert!(path_ok(good), "{good}");
        }
        for bad in [
            "",
            "Items/abc",
            "//evil.example/x.jpg",
            "https://evil.example/x.jpg",
            "/a/../b",
            "/a/./b",
            "/..",
            "/a%2e%2e/b",
            "/a%2E%2E/b",
            "/x%2f%2fevil",
            "/a\\b",
            "/user@host/x",
            "/a#b",
            "/a b",
            "/a\nb",
            "/caf\u{e9}",
            "/a/.%2e/b",
            "/a/%2e./b",
            "/a%2fb",
            "/a%5cb",
            "/a%25b",
            "/a%00b",
            "/a/",
            "/a//b",
            "/a?b=%25",
            "/a?b=%0a",
            "/a?b=<x>",
            "/a?b=c#d",
        ] {
            assert!(!path_ok(bad), "{bad:?}");
        }
        assert!(!path_ok(&["/", &"a".repeat(MAX_PATH_BYTES)].concat()));
    }

    #[test]
    fn a_key_names_a_path_without_showing_it() {
        let one = key(1, "http://jf.lan", "/Items/1/Images/Primary");
        assert!(key_ok(&one), "{one}");
        assert_ne!(one, key(1, "http://jf.lan", "/Items/2/Images/Primary"));
        assert_eq!(one, key(1, "http://jf.lan", "/Items/1/Images/Primary"));
        // The same path on another connection or server is another picture.
        assert_ne!(one, key(2, "http://jf.lan", "/Items/1/Images/Primary"));
        assert_ne!(one, key(1, "http://jf2.lan", "/Items/1/Images/Primary"));
        for bad in [
            "",
            "ABCDEF0123456789",
            "0123456789abcde",
            "0123456789abcdefa",
            "../etc/passwd....",
        ] {
            assert!(!key_ok(bad), "{bad}");
        }
    }

    fn drawn(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::RgbImage::new(width, height)
            .write_to(&mut out, format)
            .unwrap();
        out.into_inner()
    }

    /// A lossy WebP, 96 by 144, from a common picture program.
    const LOSSY: &[u8] = b"RIFFN\x00\x00\x00WEBPVP8 B\x00\x00\x00\xf0\x05\x00\x9d\x01*`\x00\
        \x90\x00?\xcd\xe6\xf0s?\xb83,\xa0\xa8\x03\xf09\x89in\xe1t\x90\x00ck\xa9\xbd\xc4^X\x06\
        \xba\x9b\xdcE\xe5\x80k\xa9\xbd\xc4^X\x06\xba\x9b\xd1\x00\x00\xfe\xfd\xef@\x00\x00\
        \x00\x00\x00";

    #[test]
    fn only_jpeg_png_and_webp_by_their_bytes_and_not_too_big() {
        for (format, kind) in [
            (ImageFormat::Png, "image/png"),
            (ImageFormat::Jpeg, "image/jpeg"),
            (ImageFormat::WebP, "image/webp"),
        ] {
            assert_eq!(kind_of(&drawn(96, 144, format)), Some(kind));
            assert_eq!(kind_of(&drawn(MAX_SIDE, 1, format)), Some(kind));
            // Too many pixels for a browser to be made to open.
            assert_eq!(kind_of(&drawn(MAX_SIDE + 1, 1, format)), None);
            assert_eq!(kind_of(&drawn(1, MAX_SIDE + 1, format)), None);
        }
        assert_eq!(kind_of(LOSSY), Some("image/webp"));
        // A JPEG that says it is far larger than what it holds.
        let mut huge = drawn(96, 144, ImageFormat::Jpeg);
        let frame = huge.windows(2).position(|two| two == [0xff, 0xc0]).unwrap();
        huge[frame + 5..frame + 7].copy_from_slice(&60_000_u16.to_be_bytes());
        assert_eq!(kind_of(&huge), None);
    }

    #[test]
    fn a_picture_cut_off_or_changed_anywhere_never_stops_the_reading() {
        let mut whole: Vec<Vec<u8>> = [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP]
            .into_iter()
            .map(|format| drawn(8, 8, format))
            .collect();
        whole.push(LOSSY.to_vec());
        for picture in whole {
            for at in 0..picture.len() {
                let _ = kind_of(&picture[..at]);
                for with in [0x00, 0x01, 0x7f, 0xff] {
                    let mut changed = picture.clone();
                    changed[at] = with;
                    let _ = kind_of(&changed);
                }
            }
        }
        for bad in [
            &b"<svg xmlns='http://www.w3.org/2000/svg'/>"[..],
            b"<html><script>alert(1)</script>",
            b"GIF89a\x10\0\x10\0",
            b"RIFF\0\0\0\0WAVE",
            b"\x89PNG\r\n\x1a\n",
            b"",
        ] {
            assert_eq!(kind_of(bad), None);
        }
    }

    #[test]
    fn kept_pictures_are_per_connection_and_address_and_room_is_made() {
        let now = 1_000;
        keep(
            (77, "http://a".into(), "/p".into()),
            "image/png",
            vec![1; 10],
            now,
        );
        assert!(kept(77, "http://a", "/p", now).is_some());
        // Pointed at another server: not the old one's picture.
        assert!(kept(77, "http://b", "/p", now).is_none());
        assert!(kept(78, "http://a", "/p", now).is_none());
        // An hour on, fetched again.
        assert!(kept(77, "http://a", "/p", now + KEEP_FOR).is_none());
    }
}
