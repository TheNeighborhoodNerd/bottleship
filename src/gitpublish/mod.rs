//! Publishing a site from Git (step 34, `f28`).
//!
//! A site may have one Git source: a Forgejo (or Gitea) or GitHub
//! repository, a branch, and a folder in it holding the finished site. The
//! Git host's webhook tells Bottleship about a push; Bottleship checks the
//! webhook's signature (HMAC-SHA256 with a secret it made), and for a push
//! to the branch downloads that branch as a zip from the host's API and
//! publishes it as a new version, through the same checks as an upload.
//! Bottleship doesn't run site builders: a site that needs building uses a
//! CI job and an admin token instead (`crate::tokens`).

use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, OptionalExtension};

use crate::fetch::{self, AppAddress, FetchError};

/// What the activity log calls these.
pub const LOG_SUBJECT: &str = "publish from Git";

/// What the webhook answers (for the Git host's delivery log).
pub const HOOK_REFUSED: &str = "signature refused\n";
pub const HOOK_NOT_A_PUSH: &str = "ignored: not a push\n";
pub const HOOK_OTHER_BRANCH: &str = "ignored: another branch\n";

/// The site's page, at its Git section.
pub fn site_page(site: i64) -> String {
    format!("/admin/pages/subdomains/website?id={site}#git")
}

/// The activity log's words for a Git source set up for a site.
pub fn log_words(address: &str, repository: &str) -> String {
    [address, " ← ", repository].concat()
}

/// Who a publish from Git is by, in a site's versions and the log.
pub fn uploader_label(repository: &Repository) -> String {
    [
        "Git: ",
        repository.owner.as_str(),
        "/",
        repository.name.as_str(),
    ]
    .concat()
}

/// A short result with a detail in brackets.
pub fn with_detail(result: &str, detail: &str) -> String {
    [result, " (", detail, ")"].concat()
}

/// A site's address, if it exists.
pub fn site_address(db: &Connection, site: i64) -> rusqlite::Result<Option<String>> {
    db.prepare("SELECT address FROM sites WHERE id = ?1")?
        .query_row([site], |row| row.get(0))
        .optional()
}

/// Removes a site's Git source.
pub fn remove(db: &Connection, site: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM git_sources WHERE site_id = ?1", [site])?;
    Ok(())
}

/// The biggest archive downloaded from a Git host.
pub const MAX_ARCHIVE_BYTES: usize = 256 * 1024 * 1024;
/// The biggest webhook body read.
pub const MAX_HOOK_BYTES: usize = 5 * 1024 * 1024;
const DOWNLOAD_WAIT: Duration = Duration::from_secs(120);
/// GitHub's API and where it sends downloads.
pub const GITHUB_API: &str = "https://api.github.com";
pub const GITHUB_DOWNLOADS: &str = "codeload.github.com";

/// What kind of Git host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKind {
    /// Forgejo or Gitea (the same API).
    Forgejo,
    GitHub,
}

impl HostKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Forgejo => "forgejo",
            Self::GitHub => "github",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "forgejo" => Some(Self::Forgejo),
            "github" => Some(Self::GitHub),
            _ => None,
        }
    }
}

/// A repository, as typed: `https://git.example.com/owner/repo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub kind: HostKind,
    /// `https://git.example.com` (for GitHub, its API).
    pub base: String,
    pub owner: String,
    pub name: String,
}

fn plain_name(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 100
        && text != "."
        && text != ".."
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

impl Repository {
    /// Reads a repository's web address. Forgejo may be `http://` (at home);
    /// GitHub must be `https://github.com/…`.
    pub fn parse(kind: HostKind, typed: &str) -> Option<Self> {
        let typed = typed.trim().trim_end_matches('/');
        let typed = typed.strip_suffix(".git").unwrap_or(typed);
        let (scheme, rest) = typed.split_once("://")?;
        if scheme != "https" && !(scheme == "http" && kind == HostKind::Forgejo) {
            return None;
        }
        let mut parts = rest.split('/');
        let host = parts.next()?;
        let owner = parts.next()?;
        let name = parts.next()?;
        if parts.next().is_some() || !plain_name(owner) || !plain_name(name) {
            return None;
        }
        let base = match kind {
            HostKind::GitHub if host.eq_ignore_ascii_case("github.com") => GITHUB_API.to_string(),
            HostKind::GitHub => return None,
            HostKind::Forgejo => {
                let base = [scheme, "://", host].concat();
                AppAddress::parse_connection(&base)?;
                base
            }
        };
        Some(Self {
            kind,
            base,
            owner: owner.to_string(),
            name: name.to_string(),
        })
    }

    /// The API path for a branch's zip.
    pub fn archive_path(&self, branch: &str) -> String {
        match self.kind {
            HostKind::Forgejo => format!(
                "/api/v1/repos/{}/{}/archive/{branch}.zip",
                self.owner, self.name
            ),
            HostKind::GitHub => format!("/repos/{}/{}/zipball/{branch}", self.owner, self.name),
        }
    }

    /// How the read token is sent.
    fn token_header(&self, token: &str) -> String {
        match self.kind {
            HostKind::Forgejo => ["token ", token].concat(),
            HostKind::GitHub => ["Bearer ", token].concat(),
        }
    }

    /// The repository's address as shown.
    pub fn shown(&self) -> String {
        match self.kind {
            HostKind::GitHub => format!("https://github.com/{}/{}", self.owner, self.name),
            HostKind::Forgejo => format!("{}/{}/{}", self.base, self.owner, self.name),
        }
    }
}

/// A branch name: letters, digits, `.`, `_`, `-`, `/`; no `..`.
pub fn branch_ok(branch: &str) -> bool {
    !branch.is_empty()
        && branch.len() <= 100
        && !branch.contains("..")
        && !branch.starts_with('/')
        && !branch.ends_with('/')
        && branch
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
}

/// A folder inside the repository (empty: the top). Plain names joined by `/`.
pub fn folder_ok(folder: &str) -> bool {
    let folder = folder.trim_matches('/');
    folder.is_empty() || (folder.len() <= 200 && folder.split('/').all(plain_name))
}

/// Which signature a webhook carries, and the event it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookEvent {
    Push,
    Ping,
    Other,
}

/// The event a webhook says it is.
pub fn hook_event(headers: &axum::http::HeaderMap) -> HookEvent {
    let event = ["x-forgejo-event", "x-gitea-event", "x-github-event"]
        .iter()
        .find_map(|name| headers.get(*name)?.to_str().ok())
        .unwrap_or("");
    match event {
        "push" => HookEvent::Push,
        "ping" => HookEvent::Ping,
        _ => HookEvent::Other,
    }
}

/// Checks a webhook's signature: HMAC-SHA256 of the body with `secret`,
/// compared in constant time. Forgejo and Gitea send it as hex in
/// `X-Forgejo-Signature` / `X-Gitea-Signature`; GitHub as `sha256=` and hex
/// in `X-Hub-Signature-256`.
/// Whether the request carries the signature header this kind of host sends
/// (checked before the body is read).
pub fn has_signature(kind: HostKind, headers: &axum::http::HeaderMap) -> bool {
    match kind {
        HostKind::Forgejo => ["x-forgejo-signature", "x-gitea-signature"]
            .iter()
            .any(|name| headers.contains_key(*name)),
        HostKind::GitHub => headers.contains_key("x-hub-signature-256"),
    }
}

pub fn signature_ok(
    kind: HostKind,
    headers: &axum::http::HeaderMap,
    body: &[u8],
    secret: &str,
) -> bool {
    let sent = match kind {
        HostKind::Forgejo => ["x-forgejo-signature", "x-gitea-signature"]
            .iter()
            .find_map(|name| headers.get(*name)?.to_str().ok())
            .map(str::to_string),
        HostKind::GitHub => headers
            .get("x-hub-signature-256")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("sha256="))
            .map(str::to_string),
    };
    let Some(sent) = sent else {
        return false;
    };
    let Ok(mut mac) = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    let expected = crate::auth::hex(&mac.finalize().into_bytes());
    subtle::ConstantTimeEq::ct_eq(expected.as_bytes(), sent.to_ascii_lowercase().as_bytes()).into()
}

/// The branch a push went to (`refs/heads/<branch>`), from its JSON.
pub fn pushed_branch(body: &[u8]) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Push {
        #[serde(rename = "ref")]
        reference: String,
    }
    let push: Push = serde_json::from_slice(body).ok()?;
    push.reference
        .strip_prefix("refs/heads/")
        .map(str::to_string)
}

/// A site's Git source, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub site_id: i64,
    pub repository: Repository,
    pub branch: String,
    pub folder: String,
    pub hook_secret: Vec<u8>,
    pub read_token: Option<Vec<u8>>,
    pub set_by: Option<i64>,
    pub last_at: Option<i64>,
    pub last_result: Option<String>,
}

/// The Git source of a site, if it has one.
pub fn source(db: &Connection, site_id: i64) -> rusqlite::Result<Option<Source>> {
    let found = db
        .prepare(
            "SELECT host_kind, repository, branch, folder, hook_secret, read_token, set_by,
                    last_at, last_result
             FROM git_sources WHERE site_id = ?1",
        )?
        .query_row([site_id], |row| {
            let kind: String = row.get(0)?;
            let repository: String = row.get(1)?;
            let Some(repository) =
                HostKind::from_key(&kind).and_then(|kind| Repository::parse(kind, &repository))
            else {
                return Ok(None);
            };
            Ok(Some(Source {
                site_id,
                repository,
                branch: row.get(2)?,
                folder: row.get(3)?,
                hook_secret: row.get(4)?,
                read_token: row.get(5)?,
                set_by: row.get(6)?,
                last_at: row.get(7)?,
                last_result: row.get(8)?,
            }))
        })
        .optional()?;
    Ok(found.flatten())
}

/// Saves a site's Git source (replacing any), with its sealed secrets.
#[allow(clippy::too_many_arguments)]
pub fn save(
    db: &Connection,
    site_id: i64,
    repository: &Repository,
    branch: &str,
    folder: &str,
    hook_secret: &[u8],
    read_token: Option<&[u8]>,
    set_by: i64,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO git_sources (site_id, host_kind, repository, branch, folder, hook_secret,
             read_token, set_by)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (site_id) DO UPDATE SET host_kind = excluded.host_kind,
             repository = excluded.repository, branch = excluded.branch,
             folder = excluded.folder, hook_secret = excluded.hook_secret,
             read_token = excluded.read_token, set_by = excluded.set_by,
             last_at = NULL, last_result = NULL, last_hash = NULL",
        (
            site_id,
            repository.kind.key(),
            repository.shown(),
            branch,
            folder.trim_matches('/'),
            hook_secret,
            read_token,
            set_by,
        ),
    )?;
    Ok(())
}

/// A new webhook secret: 32 random bytes as hex.
pub fn new_secret() -> Option<String> {
    crate::auth::random_bytes::<32>()
        .ok()
        .map(|bytes| crate::auth::hex(&bytes))
}

/// Whether the admin who set up a Git source is still an admin.
pub fn still_admin(db: &Connection, set_by: Option<i64>) -> rusqlite::Result<bool> {
    let Some(set_by) = set_by else {
        return Ok(false);
    };
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1 AND role = 'admin')",
        [set_by],
        |row| row.get(0),
    )
}

/// The SHA-256 of the archive last published.
pub fn last_hash(db: &Connection, site_id: i64) -> rusqlite::Result<Option<Vec<u8>>> {
    Ok(db
        .prepare("SELECT last_hash FROM git_sources WHERE site_id = ?1")?
        .query_row([site_id], |row| row.get(0))
        .optional()?
        .flatten())
}

/// Notes the archive just published.
pub fn note_hash(db: &Connection, site_id: i64, hash: &[u8]) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE git_sources SET last_hash = ?1 WHERE site_id = ?2",
        (hash, site_id),
    )?;
    Ok(())
}

/// Notes how the last publish went (a short word for the site's page).
pub fn note_result(db: &Connection, site_id: i64, result: &str, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE git_sources SET last_at = ?1, last_result = ?2 WHERE site_id = ?3",
        (now, result, site_id),
    )?;
    Ok(())
}

/// Why a download failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadFailed {
    Unreachable(String),
    /// The host said no (wrong token, no such branch): its status.
    Status(u16),
    TooBig,
}

impl std::fmt::Display for DownloadFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(why) => write!(f, "unreachable: {why}"),
            Self::Status(status) => write!(f, "answered {status}"),
            Self::TooBig => write!(f, "too big"),
        }
    }
}

/// For tests: a certificate trusted instead of the system's.
pub type Trusted = Option<Vec<u8>>;

/// Downloads a branch as a zip. A redirect is followed once, and only to the
/// same host, or for GitHub to its download host (the read token is sent
/// only to the first; GitHub's redirect carries its own short-lived key).
pub async fn download(
    repository: &Repository,
    branch: &str,
    read_token: Option<&str>,
    trusted: Option<&[u8]>,
) -> Result<Vec<u8>, DownloadFailed> {
    download_at_most(repository, branch, read_token, trusted, MAX_ARCHIVE_BYTES).await
}

/// [`download`], for an archive of at most `most` bytes (a stack's files
/// from Git are far smaller than a site's).
pub async fn download_at_most(
    repository: &Repository,
    branch: &str,
    read_token: Option<&str>,
    trusted: Option<&[u8]>,
    most: usize,
) -> Result<Vec<u8>, DownloadFailed> {
    let base = AppAddress::parse_connection(&repository.base)
        .ok_or_else(|| DownloadFailed::Unreachable(repository.base.clone()))?;
    let auth = read_token.map(|token| repository.token_header(token));
    let with_token: Vec<(&str, &str)> = auth
        .as_deref()
        .map(|auth| vec![("Authorization", auth)])
        .unwrap_or_default();
    let path = repository.archive_path(branch);
    let words = |error: FetchError| DownloadFailed::Unreachable(error.to_string());
    let first = fetch::download(&base, &path, &with_token, most, trusted, DOWNLOAD_WAIT)
        .await
        .map_err(words)?;
    let answer = match (first.status, &first.location) {
        (301 | 302 | 303 | 307 | 308, Some(location)) => {
            // Only the redirect's scheme and host make the address; its path
            // and query (GitHub's short-lived key) are the request.
            let (scheme, rest) = location.split_once("://").unwrap_or(("", ""));
            let host_part = rest.split(['/', '?']).next().unwrap_or("");
            let path_and_query = &rest[host_part.len()..];
            let path_and_query = if path_and_query.is_empty() {
                "/"
            } else {
                path_and_query
            };
            let next = AppAddress::parse_connection(&[scheme, "://", host_part].concat())
                // The same server (scheme, host and port), or GitHub's own
                // download host on 443 (review, 2026-11-18).
                .filter(|next| {
                    let same = next.secure == base.secure
                        && next.host == base.host
                        && next.port == base.port;
                    same || (repository.kind == HostKind::GitHub
                        && next.secure
                        && next.port == 443
                        && next.host.eq_ignore_ascii_case(GITHUB_DOWNLOADS))
                })
                .ok_or(DownloadFailed::Status(first.status))?;
            // The same host gets the token again; GitHub's download host never does.
            let headers: &[(&str, &str)] = if next.host == base.host && next.port == base.port {
                &with_token
            } else {
                &[]
            };
            fetch::download(&next, path_and_query, headers, most, trusted, DOWNLOAD_WAIT)
                .await
                .map_err(words)?
        }
        _ => first,
    };
    match (answer.status, answer.body) {
        (200, Some(body)) => Ok(body),
        (200, None) => Err(DownloadFailed::TooBig),
        (status, _) => Err(DownloadFailed::Status(status)),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use axum::http::HeaderMap;

    #[test]
    fn repository_addresses_are_read_strictly() {
        let forgejo =
            Repository::parse(HostKind::Forgejo, "https://git.example.com/sam/blog.git/").unwrap();
        assert_eq!(forgejo.base, "https://git.example.com");
        assert_eq!(
            forgejo.archive_path("main"),
            "/api/v1/repos/sam/blog/archive/main.zip"
        );
        let github = Repository::parse(HostKind::GitHub, "https://github.com/sam/blog").unwrap();
        assert_eq!(github.base, GITHUB_API);
        assert_eq!(github.archive_path("main"), "/repos/sam/blog/zipball/main");
        assert!(Repository::parse(HostKind::Forgejo, "http://forgejo.lan:3000/sam/blog").is_some());
        for bad in [
            "https://github.com/sam",
            "https://github.com/sam/blog/tree/main",
            "http://github.com/sam/blog",
            "https://evil.example/sam/blog",
            "https://github.com/../blog",
            "ftp://git.example.com/sam/blog",
        ] {
            assert!(Repository::parse(HostKind::GitHub, bad).is_none(), "{bad}");
        }
        assert!(Repository::parse(HostKind::Forgejo, "https://git.example.com/sam/b%2e").is_none());
    }

    #[test]
    fn branches_and_folders_are_plain() {
        assert!(branch_ok("main") && branch_ok("release/2026") && !branch_ok("../x"));
        assert!(!branch_ok("a b") && !branch_ok(""));
        assert!(folder_ok("") && folder_ok("public") && folder_ok("site/out"));
        assert!(!folder_ok("../etc") && !folder_ok("a/../b") && !folder_ok("a b"));
    }

    fn signed(secret: &str, body: &[u8]) -> String {
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(body);
        crate::auth::hex(&mac.finalize().into_bytes())
    }

    #[test]
    fn webhooks_count_only_with_their_signature() {
        let body = br#"{"ref":"refs/heads/main"}"#;
        let mut forgejo = HeaderMap::new();
        forgejo.insert(
            "x-forgejo-signature",
            signed("s3cret", body).parse().unwrap(),
        );
        assert!(signature_ok(HostKind::Forgejo, &forgejo, body, "s3cret"));
        assert!(!signature_ok(HostKind::Forgejo, &forgejo, body, "other"));
        assert!(!signature_ok(HostKind::Forgejo, &forgejo, b"{}", "s3cret"));
        assert!(!signature_ok(HostKind::GitHub, &forgejo, body, "s3cret"));
        let mut github = HeaderMap::new();
        github.insert(
            "x-hub-signature-256",
            ["sha256=", &signed("s3cret", body)]
                .concat()
                .parse()
                .unwrap(),
        );
        assert!(signature_ok(HostKind::GitHub, &github, body, "s3cret"));
        assert!(!signature_ok(
            HostKind::GitHub,
            &HeaderMap::new(),
            body,
            "s3cret"
        ));
        assert_eq!(pushed_branch(body).as_deref(), Some("main"));
        assert_eq!(pushed_branch(br#"{"ref":"refs/tags/v1"}"#), None);
    }
}
