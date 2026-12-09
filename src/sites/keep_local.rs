//! "Keep it local" (#464, 2026-12-03, in 0.0.2): one button that downloads
//! the blocked fonts, styles, scripts and pictures an upload asks for, once,
//! on the server, stores them in a new version of the upload, and points the
//! upload at them. Visitors' browsers then get them from Bottleship: no
//! tracking, and no outside site that can change the page later.
//!
//! This part works on files in memory and takes the download as a function,
//! so it is tested without the network; the web part passes
//! [`download`], which fetches from the internet only (never an address at
//! home or on this machine).

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;

use sha2::{Digest, Sha256};

use super::outside::{self, Kind, Outside};

/// The most one file may be.
pub const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
/// The most all the downloads together may be.
pub const MAX_TOTAL_BYTES: usize = 40 * 1024 * 1024;
/// The most files one press downloads.
pub const MAX_FILES: usize = 100;
/// How deep stylesheets are followed: a page's stylesheet, the stylesheet it
/// imports, and the fonts and pictures that one names.
const MAX_DEPTH: usize = 3;
/// The folder the downloaded files go in, inside the upload.
pub const FOLDER: &str = "outside";

/// A download: the address, and its contents (`None` when it failed, was
/// too big or wasn't `https`).
pub type Download<'a> = Pin<Box<dyn Future<Output = Option<Vec<u8>>> + Send + 'a>>;

/// What one press did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// How many files were downloaded and kept.
    pub kept: usize,
    /// The addresses that couldn't be downloaded (still blocked).
    pub failed: Vec<String>,
}

/// The kinds of outside file kept: what a page needs to look and work
/// right. Frames, video and early connections stay outside (frames become
/// "click to load").
pub fn is_kept(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Font | Kind::Style | Kind::Script | Kind::Picture
    )
}

/// The address to download: `https://` for `//` and `http://` ones (a page
/// on Bottleship is never fetched over plain `http`), with HTML's `&amp;`
/// read as `&`.
fn full_address(written: &str) -> Option<url::Url> {
    let written = written.trim().replace("&amp;", "&");
    let lower = written.to_ascii_lowercase();
    let full = if lower.starts_with("https://") {
        written
    } else if lower.starts_with("http://") {
        ["https://", &written[7..]].concat()
    } else if written.starts_with("//") {
        ["https:", &written].concat()
    } else {
        return None;
    };
    let mut url = url::Url::parse(&full).ok()?;
    url.set_fragment(None);
    (url.scheme() == "https" && url.host_str().is_some()).then_some(url)
}

/// Where a downloaded file goes in the upload:
/// `outside/<site>/<8 hex digits>-<name>`, the name made plain.
fn local_path(url: &url::Url, kind: Kind) -> String {
    // An IPv6 address comes in brackets, which a file name can't hold.
    let host: String = url
        .host_str()
        .unwrap_or("site")
        .to_ascii_lowercase()
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() || matches!(letter, '.' | '-') {
                letter
            } else {
                '-'
            }
        })
        .collect();
    let digest = Sha256::digest(url.as_str().as_bytes());
    let tag = crate::auth::hex(&digest[..4]);
    let last = url
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .unwrap_or_default();
    let mut name: String = last
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() || matches!(letter, '.' | '-' | '_') {
                letter.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(60)
        .collect();
    name = name.trim_matches(['.', '-']).to_string();
    // A name with no ending (a font service's CSS, a script service's
    // address) gets one, so the file is served as what it is.
    let ending = match kind {
        Kind::Style => ".css",
        Kind::Script => ".js",
        _ => "",
    };
    if name.is_empty() {
        name = "file".to_string();
    }
    if !ending.is_empty() && !name.ends_with(ending) {
        name.push_str(ending);
    }
    format!("{FOLDER}/{host}/{tag}-{name}")
}

/// The way from the folder of `from` to `to`, both paths inside the upload:
/// `../outside/a.css`.
fn relative(from: &str, to: &str) -> String {
    let depth = from.matches('/').count();
    let mut way = "../".repeat(depth);
    way.push_str(to);
    way
}

/// Replaces the given places in `text`, from the end so earlier places stay
/// right.
fn replaced(text: &str, mut changes: Vec<(usize, usize, String)>) -> String {
    changes.sort_by_key(|change| std::cmp::Reverse(change.0));
    let mut out = text.to_string();
    let mut last_start = usize::MAX;
    for (start, end, with) in changes {
        // Overlapping places can't happen with what the reader gives, but
        // never let one cut into another.
        if end > last_start || end > out.len() || start > end {
            continue;
        }
        out.replace_range(start..end, &with);
        last_start = start;
    }
    out
}

/// Takes the `integrity` check off tags that now point at a kept copy: the
/// copy of a stylesheet names its fonts differently, so its fingerprint
/// changed, and it comes from Bottleship itself now anyway.
fn without_integrity(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        let Some(close) = rest[open..].find('>').map(|close| open + close) else {
            break;
        };
        out.push_str(&rest[..open]);
        let tag = &rest[open..=close];
        let points_here = ["\"outside/", "'outside/", "=outside/", "/outside/"]
            .iter()
            .any(|mark| tag.contains(mark));
        let lower = tag.to_ascii_lowercase();
        match (points_here, lower.find(" integrity=")) {
            (true, Some(at)) => {
                let value = at + " integrity=".len();
                let end = match tag.as_bytes().get(value) {
                    Some(quote @ (b'"' | b'\'')) => tag[value + 1..]
                        .find(char::from(*quote))
                        .map_or(tag.len() - 1, |end| value + 1 + end + 1),
                    _ => tag[value..]
                        .find(|letter: char| letter.is_ascii_whitespace() || letter == '>')
                        .map_or(tag.len() - 1, |end| value + end),
                };
                out.push_str(&tag[..at]);
                out.push_str(&tag[end..]);
            }
            _ => out.push_str(tag),
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

/// Downloads what `files` (the live upload: path and contents) asks for
/// from sites not in `allowed`, and gives the files of the new version with
/// those addresses pointing at the copies, plus a report. Returns `None`
/// when there is nothing to keep.
pub async fn keep_local<F>(
    files: Vec<(String, Vec<u8>)>,
    allowed: &[String],
    get: F,
) -> Option<(Vec<(String, Vec<u8>)>, Report)>
where
    F: Fn(url::Url) -> Download<'static>,
{
    // What each file of the upload asks for.
    let mut wanted: Vec<(usize, Outside, url::Url)> = Vec::new();
    for (index, (path, bytes)) in files.iter().enumerate() {
        if !outside::is_read(path) || bytes.len() as u64 > outside::MAX_READ_BYTES {
            continue;
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            continue;
        };
        for found in outside::in_file(path, text) {
            if is_kept(found.kind)
                && !allowed.contains(&found.host)
                && let Some(url) = full_address(&found.address)
            {
                wanted.push((index, found, url));
            }
        }
    }
    if wanted.is_empty() {
        return None;
    }

    let mut report = Report::default();
    // Address → where its copy is in the upload (or nothing, if it failed).
    let mut copies: HashMap<String, Option<String>> = HashMap::new();
    let mut added: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut total = 0usize;
    // Downloaded, to be read for what they ask for in turn.
    let mut queue: Vec<(url::Url, Kind, usize)> = wanted
        .iter()
        .map(|(_, found, url)| (url.clone(), found.kind, 1))
        .collect();
    let mut at = 0;
    while at < queue.len() {
        let (url, kind, depth) = queue[at].clone();
        at += 1;
        let key = url.as_str().to_string();
        if copies.contains_key(&key) {
            continue;
        }
        let got = if added.len() >= MAX_FILES {
            None
        } else {
            get(url.clone()).await.filter(|bytes| {
                bytes.len() <= MAX_FILE_BYTES && total + bytes.len() <= MAX_TOTAL_BYTES
            })
        };
        let Some(bytes) = got else {
            report.failed.push(key.clone());
            copies.insert(key, None);
            continue;
        };
        total += bytes.len();
        let path = local_path(&url, kind);
        // A stylesheet's own fonts, pictures and imports come too.
        if kind == Kind::Style
            && depth < MAX_DEPTH
            && let Ok(css) = std::str::from_utf8(&bytes)
        {
            for found in outside::css_references(css) {
                if let Ok(next) = url.join(&found.address.replace("&amp;", "&"))
                    && next.scheme() == "https"
                    && next
                        .host_str()
                        .is_some_and(|host| !allowed.iter().any(|a| a == host))
                {
                    queue.push((next, found.kind, depth + 1));
                }
            }
        }
        copies.insert(key, Some(path.clone()));
        added.insert(path, bytes);
        report.kept += 1;
    }

    // The downloaded stylesheets point at their copies (relative to where
    // each copy is), and keep anything that failed as it was.
    let mut rewritten_added = BTreeMap::new();
    for (path, bytes) in added {
        let is_css = path.ends_with(".css");
        let new = match (is_css, std::str::from_utf8(&bytes)) {
            (true, Ok(css)) => {
                let source = copies
                    .iter()
                    .find(|(_, copy)| copy.as_deref() == Some(path.as_str()))
                    .and_then(|(address, _)| url::Url::parse(address).ok());
                let mut changes = Vec::new();
                for found in outside::css_references(css) {
                    let target = source
                        .as_ref()
                        .and_then(|source| source.join(&found.address.replace("&amp;", "&")).ok());
                    if let Some(Some(copy)) =
                        target.map(|target| copies.get(target.as_str()).cloned())
                        && let Some(copy) = copy
                    {
                        changes.push((found.start, found.end, relative(&path, &copy)));
                    }
                }
                replaced(css, changes).into_bytes()
            }
            _ => bytes,
        };
        rewritten_added.insert(path, new);
    }

    // The upload's own files point at the copies.
    let mut by_file: HashMap<usize, Vec<(usize, usize, String)>> = HashMap::new();
    for (index, found, url) in &wanted {
        if let Some(Some(copy)) = copies.get(url.as_str()) {
            let path = &files[*index].0;
            by_file
                .entry(*index)
                .or_default()
                .push((found.start, found.end, relative(path, copy)));
        }
    }
    if report.kept == 0 {
        return Some((files, report));
    }
    let mut out = Vec::with_capacity(files.len() + rewritten_added.len());
    for (index, (path, bytes)) in files.into_iter().enumerate() {
        match (by_file.remove(&index), std::str::from_utf8(&bytes)) {
            (Some(changes), Ok(text)) => {
                let mut text = replaced(text, changes);
                if !path.to_ascii_lowercase().ends_with(".css") {
                    text = without_integrity(&text);
                }
                out.push((path, text.into_bytes()));
            }
            _ => out.push((path, bytes)),
        }
    }
    for (path, bytes) in rewritten_added {
        // A file of the upload with that very path stays as it was.
        if !out.iter().any(|(kept, _)| *kept == path) {
            out.push((path, bytes));
        }
    }
    Some((out, report))
}

/// The real download: `https` only, from a service on the internet (never
/// an address at home, on this machine or reserved, judged on the
/// addresses connected to, like every redirect it follows).
pub fn download(url: url::Url) -> Download<'static> {
    Box::pin(async move {
        const MOST_REDIRECTS: usize = 3;
        let wait = std::time::Duration::from_secs(15);
        let mut url = url;
        for _ in 0..=MOST_REDIRECTS {
            if url.scheme() != "https" {
                return None;
            }
            let host = url.host_str()?.to_string();
            let address = crate::fetch::AppAddress {
                host: host
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .to_string(),
                port: url.port().unwrap_or(443),
                base: String::new(),
                slash: false,
                secure: true,
            };
            let mut path = url.path().to_string();
            if let Some(query) = url.query() {
                path.push('?');
                path.push_str(query);
            }
            let got = crate::fetch::download_public(&address, &path, MAX_FILE_BYTES, wait)
                .await
                .ok()?;
            match (got.status, got.location) {
                (301 | 302 | 303 | 307 | 308, Some(location)) => {
                    url = url.join(&location).ok()?;
                }
                (200, _) => return got.body,
                _ => return None,
            }
        }
        None
    })
}

/// A zip holding `files`, to store as an upload's next version.
pub fn zipped(files: &[(String, Vec<u8>)]) -> std::io::Result<Vec<u8>> {
    use std::io::Write;
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (path, bytes) in files {
        writer
            .start_file(path.as_str(), options)
            .map_err(std::io::Error::other)?;
        writer.write_all(bytes)?;
    }
    let cursor = writer.finish().map_err(std::io::Error::other)?;
    Ok(cursor.into_inner())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn fake(url: url::Url) -> Download<'static> {
        Box::pin(async move {
            Some(match url.as_str() {
                "https://fonts.example-cdn.com/css2?family=Inter&display=swap" => b"@font-face { font-family: Inter; src: url(https://fontfiles.example-cdn.com/s/inter/v1/a.woff2) format('woff2'); }".to_vec(),
                "https://fontfiles.example-cdn.com/s/inter/v1/a.woff2" => b"wOF2-font".to_vec(),
                "https://cdn.example.net/lib/all.min.css" => b".fa { font: url(../webfonts/fa.woff2); } .x { background: url(data:image/png;base64,AA); }".to_vec(),
                "https://cdn.example.net/webfonts/fa.woff2" => b"wOF2-icons".to_vec(),
                "https://cdn.example.net/app.js" => b"console.log(1)".to_vec(),
                _ => return None,
            })
        })
    }

    fn text(files: &[(String, Vec<u8>)], path: &str) -> String {
        let found = files.iter().find(|(name, _)| name == path).unwrap();
        String::from_utf8(found.1.clone()).unwrap()
    }

    #[tokio::test]
    async fn blocked_files_are_copied_in_and_pointed_at() {
        let page = r#"<html><head>
<link href="https://fonts.example-cdn.com/css2?family=Inter&amp;display=swap" rel="stylesheet">
<link rel="stylesheet" href="//cdn.example.net/lib/all.min.css">
<script src="https://cdn.example.net/app.js"></script>
<script src="https://allowed.example.org/kept-outside.js"></script>
<img src="https://gone.example.com/missing.png">
<iframe src="https://video.example.com/embed/1"></iframe>
</head></html>"#;
        let files = vec![
            ("index.html".to_string(), page.as_bytes().to_vec()),
            (
                "about/index.html".to_string(),
                b"<link rel=stylesheet href='https://cdn.example.net/lib/all.min.css'>".to_vec(),
            ),
        ];
        let (out, report) = keep_local(files, &["allowed.example.org".to_string()], fake)
            .await
            .unwrap();
        assert_eq!(report.kept, 5, "{report:?}");
        assert_eq!(
            report.failed,
            vec!["https://gone.example.com/missing.png".to_string()]
        );

        let index = text(&out, "index.html");
        assert!(!index.contains("//fonts.example-cdn.com"), "{index}");
        assert!(!index.contains("//cdn.example.net"), "{index}");
        assert!(
            index.contains("href=\"outside/fonts.example-cdn.com/"),
            "{index}"
        );
        // What is allowed, failed or a frame is left as it was.
        assert!(index.contains("https://allowed.example.org/kept-outside.js"));
        assert!(index.contains("https://gone.example.com/missing.png"));
        assert!(index.contains("https://video.example.com/embed/1"));
        // From a folder, the way back up.
        let about = text(&out, "about/index.html");
        assert!(
            about.contains("href='../outside/cdn.example.net/"),
            "{about}"
        );

        // The font service's stylesheet points at its own font's copy.
        let css_path = out
            .iter()
            .map(|(path, _)| path.clone())
            .find(|path| {
                path.starts_with("outside/fonts.example-cdn.com/") && path.ends_with(".css")
            })
            .unwrap();
        let css = text(&out, &css_path);
        assert!(
            css.contains("url(../../outside/fontfiles.example-cdn.com/"),
            "{css}"
        );
        assert!(!css.contains("https://"), "{css}");
        // A relative font in a CDN's stylesheet is fetched from beside it.
        let icons = out
            .iter()
            .find(|(path, _)| {
                path.starts_with("outside/cdn.example.net/") && path.ends_with("fa.woff2")
            })
            .unwrap();
        assert_eq!(icons.1, b"wOF2-icons");
        let all = out
            .iter()
            .find(|(path, _)| path.ends_with("all.min.css"))
            .map(|(path, bytes)| (path.clone(), String::from_utf8(bytes.clone()).unwrap()))
            .unwrap();
        assert!(
            all.1.contains("url(../../outside/cdn.example.net/"),
            "{}",
            all.1
        );
        assert!(all.1.contains("data:image/png"), "{}", all.1);
        // Nothing left that the next press would fetch again.
        assert!(
            keep_local(out.clone(), &["allowed.example.org".to_string()], fake)
                .await
                .is_none_or(|(_, report)| report.kept == 0)
        );
    }

    #[tokio::test]
    async fn nothing_to_keep_is_none() {
        let files = vec![(
            "index.html".to_string(),
            b"<p>Mine only</p><a href='https://x.example.com'>a link</a>".to_vec(),
        )];
        assert!(keep_local(files, &[], fake).await.is_none());
    }

    #[test]
    fn copies_get_plain_names_with_the_right_ending() {
        let at = |text: &str, kind| local_path(&url::Url::parse(text).unwrap(), kind);
        let css = at(
            "https://fonts.example-cdn.com/css2?family=Inter",
            Kind::Style,
        );
        assert!(css.starts_with("outside/fonts.example-cdn.com/"), "{css}");
        assert!(css.ends_with("-css2.css"), "{css}");
        let js = at("https://cdn.example.net/", Kind::Script);
        assert!(js.ends_with("-file.js"), "{js}");
        let odd = at(
            "https://cdn.example.net/a%20b/..%2Fweird name!.png",
            Kind::Picture,
        );
        assert!(
            !odd.contains(' ') && !odd.contains("..") && !odd.contains('%'),
            "{odd}"
        );
        assert_eq!(
            relative("a/b/index.html", "outside/x.css"),
            "../../outside/x.css"
        );
        assert_eq!(
            full_address("http://cdn.example.net/a.js")
                .unwrap()
                .as_str(),
            "https://cdn.example.net/a.js"
        );
        assert!(full_address("ftp://x.example.com/a").is_none());
    }

    #[test]
    fn a_copy_loses_its_integrity_check_and_nothing_else_does() {
        let html = "<link rel=stylesheet href=\"outside/cdn.example.net/1-a.css\" integrity=\"sha512-xyz\" crossorigin=\"anonymous\">\
            <script src=\"https://kept.example.org/a.js\" integrity='sha384-abc'></script>\
            <script integrity=sha384-q src=../outside/cdn.example.net/2-b.js></script>";
        assert_eq!(
            without_integrity(html),
            "<link rel=stylesheet href=\"outside/cdn.example.net/1-a.css\" crossorigin=\"anonymous\">\
            <script src=\"https://kept.example.org/a.js\" integrity='sha384-abc'></script>\
            <script src=../outside/cdn.example.net/2-b.js></script>"
        );
    }

    #[test]
    fn the_new_version_is_a_zip_the_upload_reads() {
        let bytes = zipped(&[
            ("index.html".to_string(), b"<p>hi</p>".to_vec()),
            (
                "outside/cdn.example.net/1a2b3c4d-a.css".to_string(),
                b"p{}".to_vec(),
            ),
        ])
        .unwrap();
        assert!(bytes.starts_with(b"PK"));
    }
}
