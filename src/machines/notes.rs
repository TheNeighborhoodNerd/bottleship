//! Release notes for a waiting update, for the "What is changing" screen.
//!
//! Asked only when an admin opens that screen, only of GitHub's releases
//! list, for the project page an image names about itself: a plain `GET`
//! with `User-Agent: Bottleship/<version>` and nothing else. The image's
//! label only ever picks the owner and repository, both checked letter by
//! letter, so it can't aim the request anywhere else. The same care as the
//! new-version check: HTTPS, never an address on the inside, a size cap and a
//! time limit. One redirect is followed, and only to GitHub's own address for
//! a project that moved. What comes back is untrusted text, shown as text.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{ACCEPT, CONNECTION, HOST, LOCATION, USER_AGENT};
use tokio::net::TcpStream;

const API: &str = "api.github.com";
/// The longest a read goes on. The screen gives up sooner and shows the
/// notes the next time.
const WAIT: Duration = Duration::from_secs(30);
/// Some projects list every download with each release, megabytes of it.
const MAX_ANSWER_BYTES: usize = 4 * 1024 * 1024;
/// An answer is kept this long, and a failure this long.
const KEEP: i64 = 6 * 60 * 60;
const KEEP_FAILED: i64 = 10 * 60;
/// The most projects kept, and asked about for one screen.
const MAX_KEPT: usize = 200;
/// After GitHub says "too many", nothing is asked for this long.
const PAUSE: i64 = 10 * 60;
static PAUSED_UNTIL: AtomicI64 = AtomicI64::new(0);
pub const MAX_PROJECTS: usize = 20;
/// The most releases shown, lines of each, and letters of a line.
const MAX_RELEASES: usize = 3;
const MAX_LINES: usize = 8;
const MAX_LINE: usize = 160;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    /// `YYYY-MM-DD`.
    pub day: Option<String>,
    pub early: bool,
    pub lines: Vec<String>,
}

/// What to show for one update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notes {
    pub releases: Vec<Release>,
    /// Whether the first one is the newer image's own version. If not, it is
    /// the project's newest release and the screen says so.
    pub matched: bool,
}

/// The GitHub owner and repository a project page names.
pub fn repository(project: &str) -> Option<(String, String)> {
    let rest = project.strip_prefix("https://github.com/")?;
    let mut parts = rest.split(['/', '#', '?']);
    let owner = parts.next()?;
    let repository = parts.next()?;
    let repository = repository.strip_suffix(".git").unwrap_or(repository);
    let fine = |part: &str| {
        !part.is_empty()
            && part.len() <= 100
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    (fine(owner) && fine(repository)).then(|| (owner.to_string(), repository.to_string()))
}

/// The page with all of a project's releases.
pub fn all_releases(project: &str) -> Option<String> {
    let (owner, repository) = repository(project)?;
    Some(["https://github.com/", &owner, "/", &repository, "/releases"].concat())
}

/// `[words](address)` as its words.
fn without_links(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let (before, after) = rest.split_at(open);
        out.push_str(before);
        let link = after.get(1..).and_then(|inner| {
            let (words, tail) = inner.split_once("](")?;
            let (_, tail) = tail.split_once(')')?;
            Some((words, tail))
        });
        match link {
            Some((words, tail)) => {
                out.push_str(words);
                rest = tail;
            }
            None => {
                out.push('[');
                rest = after.get(1..).unwrap_or_default();
            }
        }
    }
    out.push_str(rest);
    out
}

/// A release's text as a few plain lines: headings, pictures, comments and
/// tags left out, list marks and emphasis taken off.
fn lines(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_comment = false;
    for line in body.lines() {
        let line = line.trim();
        if in_comment || line.starts_with("<!--") {
            in_comment = !line.contains("-->");
            continue;
        }
        if line.starts_with(['#', '<', '|', '!', '`']) || line.starts_with("---") {
            continue;
        }
        let line = line.trim_start_matches(['-', '*', '+', '>', ' ']);
        let plain: String = without_links(line)
            .replace("**", "")
            .replace("__", "")
            .replace('`', "")
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        let plain = plain.trim();
        if plain.is_empty() {
            continue;
        }
        out.push(plain.chars().take(MAX_LINE).collect());
        if out.len() >= MAX_LINES {
            break;
        }
    }
    out
}

/// GitHub's releases list, newest first, drafts left out.
pub fn read(body: &[u8]) -> Option<Vec<Release>> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let found = value
        .as_array()?
        .iter()
        .filter(|one| one.get("draft").and_then(|v| v.as_bool()) != Some(true))
        .filter_map(|one| {
            let tag: String = one
                .get("tag_name")?
                .as_str()?
                .chars()
                .filter(|c| !c.is_control())
                .take(64)
                .collect();
            let day = one
                .get("published_at")
                .and_then(|v| v.as_str())
                .and_then(|text| text.get(..10))
                .filter(|day| day.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
                .map(str::to_string);
            Some(Release {
                tag,
                day,
                early: one.get("prerelease").and_then(|v| v.as_bool()) == Some(true),
                lines: lines(one.get("body").and_then(|v| v.as_str()).unwrap_or_default()),
            })
        })
        .collect();
    Some(found)
}

/// A tag or version label without its `v`.
fn bare(version: &str) -> &str {
    version.trim().trim_start_matches(['v', 'V'])
}

/// The releases between the version here and the newer one.
pub fn pick(releases: &[Release], have: Option<&str>, will: Option<&str>) -> Option<Notes> {
    let at = |version: Option<&str>| {
        let version = bare(version?);
        releases.iter().position(|one| bare(&one.tag) == version)
    };
    let shown = match at(will) {
        Some(first) => {
            // Several only when the version here is in the list too.
            let last = at(have).filter(|last| *last > first).unwrap_or(first + 1);
            let shown = releases.get(first..last)?;
            shown.iter().take(MAX_RELEASES).cloned().collect()
        }
        None => vec![releases.iter().find(|one| !one.early)?.clone()],
    };
    Some(Notes {
        releases: shown,
        matched: at(will).is_some(),
    })
}

type Kept = (i64, Option<Arc<Vec<Release>>>);
static KEPT: Mutex<Option<HashMap<String, Kept>>> = Mutex::new(None);

/// One `GET` of a path at GitHub's API: the status, where it says to go
/// instead, and the body.
async fn get(path: &str) -> Option<(u16, Option<String>, Option<Bytes>)> {
    let request = hyper::Request::builder()
        .uri(path)
        .header(HOST, API)
        .header(CONNECTION, "close")
        .header(ACCEPT, "application/vnd.github+json")
        .header(USER_AGENT, ["Bottleship/", crate::VERSION].concat())
        .body(Full::new(Bytes::new()))
        .ok()?;
    let places: Vec<_> = tokio::net::lookup_host((API, 443)).await.ok()?.collect();
    if places.is_empty()
        || places
            .iter()
            .any(|place| crate::updates::is_inside(place.ip(), crate::fetch::home_networks()))
    {
        return None;
    }
    let tcp = TcpStream::connect(&places[..]).await.ok()?;
    let name = rustls_pki_types::ServerName::try_from(API).ok()?;
    let stream = tokio_rustls::TlsConnector::from(crate::fetch::https_config().ok()?)
        .connect(name, tcp)
        .await
        .ok()?;
    let (status, headers, body) =
        crate::fetch::exchange_with_headers(stream, request, MAX_ANSWER_BYTES)
            .await
            .ok()?;
    let to = headers
        .get(LOCATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    Some((status, to, body))
}

/// The path to ask instead for a project that moved: GitHub's own API only.
fn moved(to: &str) -> Option<&str> {
    let path = to.strip_prefix("https://api.github.com")?;
    path.starts_with("/repositories/").then_some(path)
}

/// Whether GitHub's answer says it was asked too often (it allows 60 an hour
/// without a login).
fn too_many(status: u16) -> bool {
    matches!(status, 403 | 429)
}

async fn ask(owner: &str, repository: &str, now: i64) -> Option<Vec<Release>> {
    let path = ["/repos/", owner, "/", repository, "/releases?per_page=10"].concat();
    let (mut status, to, mut body) = get(&path).await?;
    if matches!(status, 301 | 302 | 307 | 308) {
        (status, _, body) = get(moved(to.as_deref()?)?).await?;
    }
    if too_many(status) {
        PAUSED_UNTIL.store(now.saturating_add(PAUSE), Ordering::Relaxed);
    }
    if status != 200 {
        return None;
    }
    read(&body?)
}

/// The answer still good for a repository, if there is one.
fn fresh(key: &str, now: i64) -> Option<Option<Arc<Vec<Release>>>> {
    let (at, found) = KEPT.lock().ok()?.as_ref()?.get(key).cloned()?;
    let good = if found.is_some() { KEEP } else { KEEP_FAILED };
    (now.saturating_sub(at) < good).then_some(found)
}

fn key(project: &str) -> Option<(String, String, String)> {
    let (owner, repository) = repository(project)?;
    let key = [owner.as_str(), "/", &repository].concat();
    Some((key, owner, repository))
}

/// Whether nothing is being asked of GitHub for now.
pub fn paused(now: i64) -> bool {
    now < PAUSED_UNTIL.load(Ordering::Relaxed)
}

/// Whether a project's releases can be had without asking GitHub.
pub fn kept(project: &str, now: i64) -> bool {
    key(project).is_some_and(|(key, _, _)| fresh(&key, now).is_some())
}

/// The releases of a project page, from the last answer or asked now.
/// `None`: they couldn't be read.
pub async fn releases(project: &str, now: i64) -> Option<Arc<Vec<Release>>> {
    let (key, owner, repository) = key(project)?;
    if let Some(found) = fresh(&key, now) {
        return found;
    }
    if paused(now) {
        return None;
    }
    let found = tokio::time::timeout(WAIT, ask(&owner, &repository, now))
        .await
        .ok()
        .flatten()
        .map(Arc::new);
    if let Ok(mut kept) = KEPT.lock() {
        let kept = kept.get_or_insert_with(HashMap::new);
        if kept.len() >= MAX_KEPT {
            kept.clear();
        }
        kept.insert(key, (now, found.clone()));
    }
    found
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn only_a_github_project_page_names_a_repository() {
        let found = |page: &str| repository(page).map(|(o, r)| [o, r].join(" "));
        assert_eq!(
            found("https://github.com/advplyr/audiobookshelf.git"),
            Some("advplyr audiobookshelf".to_string())
        );
        assert_eq!(
            found("https://github.com/a/b/tree/main"),
            Some("a b".to_string())
        );
        assert_eq!(found("https://github.com.evil.example/a/b"), None);
        assert_eq!(found("https://github.com/a/.."), None);
        assert_eq!(found("https://github.com/a"), None);
        assert_eq!(found("http://github.com/a/b"), None);
        assert_eq!(found("https://github.com/a%2f/b"), None);
    }

    #[test]
    fn a_moved_project_is_followed_only_within_the_api() {
        assert_eq!(
            moved("https://api.github.com/repositories/1/releases?per_page=10"),
            Some("/repositories/1/releases?per_page=10")
        );
        assert_eq!(moved("https://api.github.com.example/repositories/1"), None);
        assert_eq!(moved("https://elsewhere.example/repositories/1"), None);
        assert_eq!(moved("https://api.github.com/user"), None);
    }

    #[test]
    fn githubs_too_many_is_told_apart() {
        assert!(too_many(403) && too_many(429));
        assert!(!too_many(404) && !too_many(200));
    }

    #[test]
    fn a_release_is_shown_as_plain_lines() {
        let body = "## What's new\n<!-- hidden\nstill hidden -->\n- **Faster** scans ([#1](https://x.example/1))\n\n![shot](a.png)\n* A `flag`";
        assert_eq!(lines(body), ["Faster scans (#1)", "A flag"]);
    }

    #[test]
    fn the_releases_between_the_two_versions_are_picked() {
        let body = serde_json::json!([
            { "tag_name": "v3.0.0-rc1", "prerelease": true, "body": "early" },
            { "tag_name": "v2.19.0", "published_at": "2026-12-12T08:00:00Z", "body": "new" },
            { "tag_name": "v2.18.0", "body": "middle" },
            { "tag_name": "v2.17.5", "body": "here" },
            { "tag_name": "v9", "draft": true },
        ]);
        let all = read(body.to_string().as_bytes()).unwrap();
        assert_eq!(all.len(), 4);
        let tags = |notes: &Notes| {
            notes
                .releases
                .iter()
                .map(|one| one.tag.clone())
                .collect::<Vec<_>>()
        };
        let both = pick(&all, Some("2.17.5"), Some("2.19.0")).unwrap();
        assert_eq!(tags(&both), ["v2.19.0", "v2.18.0"]);
        assert!(both.matched);
        assert_eq!(both.releases[0].day.as_deref(), Some("2026-12-12"));
        // The version here isn't in the list: only the newer one's own.
        let one = pick(&all, Some("1.0"), Some("2.19.0")).unwrap();
        assert_eq!(tags(&one), ["v2.19.0"]);
        // No release of that name: the newest full one, said to be so.
        let newest = pick(&all, None, Some("nightly")).unwrap();
        assert_eq!(tags(&newest), ["v2.19.0"]);
        assert!(!newest.matched);
    }
}
