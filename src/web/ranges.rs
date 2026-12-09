//! Sending a hosted website's file, whole or in part (`Range: bytes=…`).
//!
//! Byte ranges are what lets a browser play a video from the middle, or
//! seek in it, without fetching the whole file; Safari won't play video at
//! all without them. Files on disk are streamed in pieces, never read whole
//! into memory (the size limits were dropped, 2026-11-13).
//!
//! Only one range per request is served. A request for several at once is
//! answered with the whole file, which the standard allows.

use std::io::SeekFrom;

use axum::body::{Body, Bytes};
use axum::http::HeaderMap;
use axum::http::header::{IF_RANGE, RANGE};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::sites::{FileBody, SiteFile};

/// How much of a file is read from disk at a time.
const PIECE: usize = 64 * 1024;

/// What part of a file a request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    Whole,
    /// From `start` for `len` bytes (`len` at least 1).
    Part {
        start: u64,
        len: u64,
    },
    /// A range that lies wholly past the end of the file.
    Unsatisfiable,
}

/// Reads the `Range` header against a file of `size` bytes. `tag` is the
/// file's cache tag: an `If-Range` naming another version means "send it
/// whole".
pub fn wanted(headers: &HeaderMap, size: u64, tag: &str) -> Wanted {
    let mut ranges = headers.get_all(RANGE).iter();
    let (Some(range), None) = (ranges.next(), ranges.next()) else {
        return Wanted::Whole;
    };
    if let Some(if_range) = headers.get(IF_RANGE)
        && if_range.to_str().ok().map(str::trim) != Some(tag)
    {
        return Wanted::Whole;
    }
    let Some(spec) = range
        .to_str()
        .ok()
        .and_then(|text| text.trim().strip_prefix("bytes="))
    else {
        return Wanted::Whole;
    };
    // Several ranges at once: the whole file instead.
    if spec.contains(',') {
        return Wanted::Whole;
    }
    let Some((first, last)) = spec.trim().split_once('-') else {
        return Wanted::Whole;
    };
    let number = |text: &str| -> Option<u64> {
        let text = text.trim();
        (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse().ok())
            .flatten()
    };
    match (first.trim().is_empty(), number(first), number(last)) {
        // `bytes=-500`: the last 500 bytes.
        (true, _, Some(suffix)) => {
            if suffix == 0 || size == 0 {
                return Wanted::Unsatisfiable;
            }
            let len = suffix.min(size);
            Wanted::Part {
                start: size - len,
                len,
            }
        }
        // `bytes=100-` or `bytes=100-199`.
        (false, Some(start), last) => {
            if start >= size {
                return Wanted::Unsatisfiable;
            }
            let end = match (last, last_is_empty(last, spec)) {
                (Some(last), _) if last >= start => last.min(size - 1),
                (None, true) => size - 1,
                _ => return Wanted::Whole,
            };
            Wanted::Part {
                start,
                len: end - start + 1,
            }
        }
        _ => Wanted::Whole,
    }
}

/// Whether `bytes=100-` left the end out (as opposed to writing nonsense).
fn last_is_empty(last: Option<u64>, spec: &str) -> bool {
    last.is_none() && spec.trim().ends_with('-')
}

/// The body for `len` bytes of the file from `start`.
pub async fn body(file: &SiteFile, start: u64, len: u64) -> std::io::Result<Body> {
    match &file.body {
        FileBody::Stored(data) => {
            let from = usize::try_from(start).unwrap_or(usize::MAX);
            let to = usize::try_from(start.saturating_add(len)).unwrap_or(usize::MAX);
            let part = data.get(from..to.min(data.len())).unwrap_or_default();
            Ok(Body::from(part.to_vec()))
        }
        FileBody::OnDisk(path) => {
            let mut opened = tokio::fs::File::open(path).await?;
            opened.seek(SeekFrom::Start(start)).await?;
            let pieces =
                futures_util::stream::unfold((opened, len), |(mut opened, left)| async move {
                    if left == 0 {
                        return None;
                    }
                    let want = usize::try_from(left).unwrap_or(PIECE).min(PIECE);
                    let mut piece = vec![0u8; want];
                    match opened.read(&mut piece).await {
                        // The file is shorter than the database says.
                        Ok(0) => Some((
                            Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof)),
                            (opened, 0),
                        )),
                        Ok(got) => {
                            piece.truncate(got);
                            Some((Ok(Bytes::from(piece)), (opened, left - got as u64)))
                        }
                        Err(error) => Some((Err(error), (opened, 0))),
                    }
                });
            Ok(Body::from_stream(pieces))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use axum::http::HeaderValue;

    fn asking(range: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(RANGE, HeaderValue::from_str(range).unwrap());
        headers
    }

    #[test]
    fn ranges_are_read_the_way_browsers_send_them() {
        let part = |start, len| Wanted::Part { start, len };
        assert_eq!(wanted(&HeaderMap::new(), 1000, "\"t\""), Wanted::Whole);
        assert_eq!(wanted(&asking("bytes=0-99"), 1000, "\"t\""), part(0, 100));
        assert_eq!(wanted(&asking("bytes=900-"), 1000, "\"t\""), part(900, 100));
        assert_eq!(wanted(&asking("bytes=-100"), 1000, "\"t\""), part(900, 100));
        // Past the end is cut to the end.
        assert_eq!(
            wanted(&asking("bytes=990-5000"), 1000, "\"t\""),
            part(990, 10)
        );
        assert_eq!(wanted(&asking("bytes=-5000"), 1000, "\"t\""), part(0, 1000));
        // Wholly past the end.
        assert_eq!(
            wanted(&asking("bytes=1000-"), 1000, "\"t\""),
            Wanted::Unsatisfiable
        );
        assert_eq!(
            wanted(&asking("bytes=-0"), 1000, "\"t\""),
            Wanted::Unsatisfiable
        );
        // Nonsense, other units and several ranges: the whole file.
        for odd in [
            "bytes=5-2",
            "bytes=a-b",
            "lines=1-2",
            "bytes=0-1,5-6",
            "bytes=",
            "bytes=-",
        ] {
            assert_eq!(wanted(&asking(odd), 1000, "\"t\""), Wanted::Whole, "{odd}");
        }
    }

    #[test]
    fn a_range_for_another_version_gets_the_whole_file() {
        let mut headers = asking("bytes=0-9");
        headers.insert(IF_RANGE, HeaderValue::from_static("\"old\""));
        assert_eq!(wanted(&headers, 1000, "\"new\""), Wanted::Whole);
        headers.insert(IF_RANGE, HeaderValue::from_static("\"new\""));
        assert_eq!(
            wanted(&headers, 1000, "\"new\""),
            Wanted::Part { start: 0, len: 10 }
        );
    }
}
