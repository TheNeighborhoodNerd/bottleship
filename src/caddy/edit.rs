//! Changing the owner's Caddyfile (#515; 2026-12-10).
//!
//! On (2026-12-11) unless `BOTTLESHIP_CADDYFILE_EDIT=off` is set where
//! Bottleship is started: no page can switch it back on. The file must also be
//! one Bottleship may write to. Every change is first a [`Draft`] the
//! owner looks at; saving it
//!
//! 1. refuses if the file changed since;
//! 2. has Caddy read the new file, and for a tidied one compares what Caddy
//!    makes of the old and the new: they must be the same;
//! 3. keeps the old file in the database;
//! 4. writes the new one, and reloads Caddy. If Caddy refuses, the old file
//!    goes back.
//!
//! Drafts are only in memory: a Caddyfile can hold passwords.

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::layout::{self, EditRefused, EditableSite, Headings};
use super::{AdminError, Caddy, admin, caddyfile, read_caddyfile};
use crate::auth::{AccountId, AuthError, Event, TwoStepAdminSession, record_admin_change};

/// The most a Caddyfile edited here may hold.
pub const MAX_BYTES: usize = 256 * 1024;
/// What the owner sets to switch it off.
pub const SWITCH: &str = "BOTTLESHIP_CADDYFILE_EDIT=off";
/// How long a draft waits to be saved.
const DRAFT_SECONDS: i64 = 30 * 60;
/// How many earlier files are kept.
const BACKUPS_KEPT: i64 = 20;

/// A change that was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The whole file, typed.
    Text(String),
    Reformat,
    Organize,
    Import,
    Upstream {
        address: String,
        to: String,
    },
    /// What people type to reach the site: all its addresses, as typed.
    Addresses {
        address: String,
        to: String,
    },
    Gate {
        address: String,
        on: bool,
    },
    Remove {
        address: String,
    },
    Add {
        address: String,
        to: String,
        gated: bool,
    },
    /// Bottleship's sign-in before these sites, in place of Organizr's.
    Switch(Vec<String>),
    /// An earlier file, by its number.
    Restore(i64),
}

impl Change {
    /// It must not change anything Caddy does.
    fn only_tidies(&self) -> bool {
        matches!(self, Self::Reformat | Self::Organize)
    }
}

/// A change waiting for the owner to say yes.
pub struct Draft {
    code: String,
    account: AccountId,
    before: String,
    after: String,
    tidies: bool,
    made_at: i64,
    /// A site's addresses before and after, when the change is to them.
    moved: Option<(Vec<String>, Vec<String>)>,
}

/// What the owner is shown of a [`Draft`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub code: String,
    pub before: String,
    pub after: String,
    /// Organize: sorting the sites would have changed something, so they
    /// stayed in their order.
    pub order_kept: bool,
    /// The change takes out the line that brings in Bottleship's own file.
    pub loses_import: bool,
}

/// Why a change wasn't made. The file is as it was, except where it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Not allowed where Bottleship is started.
    Off,
    Unreadable(String),
    /// The file changed since the owner looked at it.
    Changed,
    Edit(EditRefused),
    TooBig,
    /// It would be the same file.
    Nothing,
    BadAddress,
    BadPlace,
    /// Tidying it would change what Caddy does.
    WouldDiffer,
    /// It would change how Bottleship reaches Caddy, so Bottleship couldn't
    /// put it back.
    ControlAddress,
    Caddy(AdminError),
    /// Caddy stopped answering, and the old file couldn't be loaded again.
    CaddyUnsure(String),
    /// Bottleship's sign-in isn't in Caddy yet.
    NoGate,
    /// The draft is too old, or was saved already.
    NoDraft,
    CouldNotWrite(String),
    /// Caddy refused the new file, and the old one couldn't be written back.
    NotPutBack(String),
}

impl Problem {
    /// After a save that failed: the old file is the one in place, and the one
    /// Caddy runs. Not so where the new file may be live (`CaddyUnsure`,
    /// `NotPutBack`): what was remembered about the new one is kept then.
    fn old_file_is_back(&self) -> bool {
        matches!(self, Self::CouldNotWrite(_) | Self::Caddy(_))
    }
}

/// An earlier file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub id: i64,
    pub saved_at: i64,
}

/// What the page needs to know.
pub struct Editor {
    pub path: PathBuf,
    /// Bottleship may write the file, or the reason it can't.
    pub writable: Result<(), String>,
    pub has_import: bool,
    /// The sites, or the line Bottleship doesn't understand.
    pub sites: Result<Vec<EditableSite>, layout::NotUnderstood>,
    pub backups: Vec<Backup>,
}

/// The same text has the same mark, so the page can tell that the file
/// changed while someone was typing.
pub fn mark(text: &str) -> String {
    use sha2::{Digest, Sha256};
    crate::auth::hex(&Sha256::digest(text.as_bytes()))
}

impl Caddy {
    /// What the page shows. `Err(Problem::Off)` unless it is allowed.
    pub async fn editor(&self) -> Result<Result<Editor, Problem>, AuthError> {
        if !self.paths.edit {
            return Ok(Err(Problem::Off));
        }
        let path = self.paths.caddyfile.clone();
        let text = match read_caddyfile(&path).await {
            Ok(text) => text,
            Err(reason) => return Ok(Err(Problem::Unreadable(reason))),
        };
        let writable = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .map(drop)
            .map_err(|error| error.to_string());
        let backups = self
            .read(|db| {
                db.prepare("SELECT id, saved_at FROM caddyfile_backups ORDER BY id DESC")?
                    .query_map([], |row| {
                        Ok(Backup {
                            id: row.get(0)?,
                            saved_at: row.get(1)?,
                        })
                    })?
                    .collect()
            })
            .await?;
        Ok(Ok(Editor {
            path,
            writable,
            has_import: caddyfile::read(&text).imports_exactly(&self.paths.import_pattern()),
            sites: layout::sites(&text),
            backups,
        }))
    }

    /// The file itself, for the text box.
    pub async fn caddyfile_text(&self) -> Result<String, Problem> {
        if !self.paths.edit {
            return Err(Problem::Off);
        }
        read_caddyfile(&self.paths.caddyfile)
            .await
            .map_err(Problem::Unreadable)
    }

    /// The Caddyfile for the Import page, which shows only the addresses in
    /// it. Reading needs no leave to change it.
    pub async fn text_to_bring(&self) -> Result<String, String> {
        read_caddyfile(&self.paths.caddyfile).await
    }

    /// Works a change out and has Caddy check it. Nothing is written.
    /// `seen`: the [`mark`] of the file the owner was looking at.
    pub async fn draft(
        &self,
        account: AccountId,
        change: Change,
        seen: Option<&str>,
        headings: &Headings<'_>,
        now: i64,
    ) -> Result<Result<Preview, Problem>, AuthError> {
        let before = match self.caddyfile_text().await {
            Ok(text) => text,
            Err(problem) => return Ok(Err(problem)),
        };
        if seen.is_some_and(|seen| seen != mark(&before)) {
            return Ok(Err(Problem::Changed));
        }
        let tidies = change.only_tidies();
        let moved_site = match &change {
            Change::Addresses { address, .. } => Some(address.clone()),
            _ => None,
        };
        let mut order_kept = false;
        let checked = match change {
            Change::Organize => {
                // Sorted if Caddy sees no difference; else only grouped.
                let sorted = self
                    .tidied(&before, layout::organize(&before, headings, true))
                    .await;
                if sorted == Err(Problem::WouldDiffer) {
                    order_kept = true;
                    self.tidied(&before, layout::organize(&before, headings, false))
                        .await
                } else {
                    sorted
                }
            }
            Change::Reformat => self.tidied(&before, layout::reformat(&before)).await,
            Change::Restore(id) => {
                let found = self
                    .read(move |db| {
                        rusqlite::OptionalExtension::optional(db.query_row(
                            "SELECT text FROM caddyfile_backups WHERE id = ?1",
                            [id],
                            |row| row.get::<_, String>(0),
                        ))
                    })
                    .await?;
                match found {
                    Some(text) => self.checked(&before, text, false).await,
                    None => Err(Problem::NoDraft),
                }
            }
            other => match self.worked_out(&before, other).await {
                Ok(after) => self.checked(&before, after, false).await,
                Err(problem) => Err(problem),
            },
        };
        let after = match checked {
            Ok(after) => after,
            Err(problem) => return Ok(Err(problem)),
        };
        let Some(code) = super::new_key() else {
            return Err(AuthError::Random);
        };
        let pattern = self.paths.import_pattern();
        let has = |text: &str| caddyfile::read(text).imports_exactly(&pattern);
        let preview = Preview {
            code: code.clone(),
            before: before.clone(),
            after: after.clone(),
            order_kept,
            loses_import: has(&before) && !has(&after),
        };
        let moved = moved_site.and_then(|address| moved_addresses(&before, &after, &address));
        *self.draft.lock().await = Some(Draft {
            code,
            account,
            before,
            after,
            tidies,
            made_at: now,
            moved,
        });
        Ok(Ok(preview))
    }

    /// The file after a change to some of it.
    async fn worked_out(&self, before: &str, change: Change) -> Result<String, Problem> {
        let gates = matches!(
            change,
            Change::Gate { on: true, .. } | Change::Add { gated: true, .. } | Change::Switch(_)
        );
        if gates && !self.gate_is_in(before).await {
            return Err(Problem::NoGate);
        }
        let edited = match change {
            Change::Text(text) => Ok(layout::plain_endings(&text)),
            Change::Import => layout::add_import(before, &self.paths.import_line()),
            Change::Upstream { address, to } => {
                let to = place(&to).await?;
                layout::set_upstream(before, &address, &to)
            }
            Change::Addresses { address, to } => {
                let sites = layout::sites(before).map_err(|at| Problem::Edit(at.into()))?;
                let now = sites
                    .into_iter()
                    .find(|site| site.address == address)
                    .ok_or(Problem::Edit(EditRefused::NoSuchSite))?
                    .addresses;
                let to = addresses(&to, &now).ok_or(Problem::BadAddress)?;
                layout::set_addresses(before, &address, &to)
            }
            Change::Gate { address, on } => layout::set_gate(before, &address, on),
            Change::Switch(addresses) => {
                super::bring::switched(before, &self.paths.upstream, &addresses)
                    .ok_or(EditRefused::NoSuchSite)
            }
            Change::Remove { address } => layout::remove(before, &address),
            Change::Add { address, to, gated } => {
                let address =
                    crate::sites::check_address(&address, None).map_err(|_| Problem::BadAddress)?;
                let to = place(&to).await?;
                layout::add(before, &address, &to, gated)
            }
            // Done by the caller.
            Change::Reformat | Change::Organize | Change::Restore(_) => {
                return Err(Problem::Nothing);
            }
        };
        edited.map_err(Problem::Edit)
    }

    /// Caddy knows `import bottleship_gate`: this file brings in Bottleship's
    /// own, and that has been written.
    async fn gate_is_in(&self, text: &str) -> bool {
        caddyfile::read(text).imports_exactly(&self.paths.import_pattern())
            && tokio::fs::read_to_string(self.paths.snippet_path())
                .await
                .is_ok_and(|own| own.contains("\n(bottleship_gate) {"))
    }

    async fn tidied(
        &self,
        before: &str,
        after: Result<String, layout::NotUnderstood>,
    ) -> Result<String, Problem> {
        let after = after.map_err(|refused| Problem::Edit(refused.into()))?;
        if !layout::same_lines(before, &after) {
            return Err(Problem::WouldDiffer);
        }
        self.checked(before, after, true).await
    }

    /// Has Caddy read the new file, and compares it with the old one.
    async fn checked(&self, before: &str, after: String, same: bool) -> Result<String, Problem> {
        if after.len() > MAX_BYTES {
            return Err(Problem::TooBig);
        }
        if after == before {
            return Err(Problem::Nothing);
        }
        let new = admin::adapt(&self.paths.admin, &after)
            .await
            .map_err(Problem::Caddy)?;
        let old = match admin::adapt(&self.paths.admin, before).await {
            Ok(old) => old,
            Err(problem) if same => return Err(Problem::Caddy(problem)),
            // The file was broken already, and this may be the repair:
            // compare with what Caddy is running.
            Err(_) => {
                let running = admin::running_config(&self.paths.admin)
                    .await
                    .map_err(Problem::Caddy)?;
                serde_json::from_str(&running).unwrap_or(Value::Null)
            }
        };
        if same && in_one_order(old.clone()) != in_one_order(new.clone()) {
            return Err(Problem::WouldDiffer);
        }
        if old.get("admin") != new.get("admin") {
            return Err(Problem::ControlAddress);
        }
        Ok(after)
    }

    /// Writes the draft's file and has Caddy load it. After a failure the old
    /// file is back, unless the problem says otherwise.
    async fn written(&self, draft: &Draft, reload: bool) -> Result<(), Problem> {
        let path = &self.paths.caddyfile;
        if let Err(problem) = write_over(path, &draft.after).await {
            // Maybe half written: back to how it was.
            return Err(match write_over(path, &draft.before).await {
                Ok(()) => Problem::CouldNotWrite(problem),
                Err(_) if unchanged(path, &draft.before).await => Problem::CouldNotWrite(problem),
                Err(_) => Problem::NotPutBack(problem),
            });
        }
        if reload && let Err(refused) = admin::load_caddyfile(&self.paths.admin, &draft.after).await
        {
            if let Err(problem) = write_over(path, &draft.before).await {
                return Err(Problem::NotPutBack(format!("{refused}\n{problem}")));
            }
            // No answer may mean Caddy did take it: back to the old one.
            if matches!(refused, AdminError::Unreachable { .. })
                && admin::load_caddyfile(&self.paths.admin, &draft.before)
                    .await
                    .is_err()
            {
                return Err(Problem::CaddyUnsure(refused.to_string()));
            }
            return Err(Problem::Caddy(refused));
        }
        Ok(())
    }

    /// Saves the draft. `reload`: else the owner restarts Caddy themselves.
    pub async fn save_draft(
        &self,
        who: &TwoStepAdminSession,
        code: &str,
        reload: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<(), Problem>, AuthError> {
        let _one_at_a_time = self.sending.lock().await;
        if !self.paths.edit {
            return Ok(Err(Problem::Off));
        }
        let draft = {
            let mut kept = self.draft.lock().await;
            match kept.take() {
                Some(draft)
                    if draft.code == code
                        && draft.account == who.account_id()
                        && now - draft.made_at < DRAFT_SECONDS =>
                {
                    draft
                }
                other => {
                    *kept = other;
                    return Ok(Err(Problem::NoDraft));
                }
            }
        };
        // Again: the files it imports may have changed since.
        if let Err(problem) = self
            .checked(&draft.before, draft.after.clone(), draft.tidies)
            .await
        {
            return Ok(Err(problem));
        }
        let path = &self.paths.caddyfile;
        match read_caddyfile(path).await {
            Ok(now_there) if now_there == draft.before => {}
            Ok(_) => return Ok(Err(Problem::Changed)),
            Err(reason) => return Ok(Err(Problem::Unreadable(reason))),
        }
        let kept = draft.before.clone();
        let moved = draft.moved.clone();
        // With the save, before the file changes: the look for new sites
        // (`found::keep_adding`) can't come in between.
        let remembered = self
            .run(move |db| {
                db.execute(
                    // Once, however often saving it fails.
                    "INSERT INTO caddyfile_backups (saved_at, text) SELECT ?1, ?2
                  WHERE ?2 IS NOT (SELECT text FROM caddyfile_backups ORDER BY id DESC LIMIT 1)",
                    (now, &kept),
                )?;
                db.execute(
                    "DELETE FROM caddyfile_backups WHERE id NOT IN
                     (SELECT id FROM caddyfile_backups ORDER BY id DESC LIMIT ?1)",
                    [BACKUPS_KEPT],
                )?;
                match &moved {
                    Some((old, new)) => super::found::remember_moved(db, old, new, now),
                    None => Ok(Vec::new()),
                }
            })
            .await?;
        if let Err(problem) = self.written(&draft, reload).await {
            // Nothing changed after all: the new addresses were never seen.
            // The problem is what the Admin is told, whatever happens here.
            if problem.old_file_is_back()
                && !remembered.is_empty()
                && let Err(error) = self
                    .run(move |db| super::found::forget(db, &remembered))
                    .await
            {
                eprintln!(
                    "Bottleship could not forget the addresses of a Caddyfile change that wasn't saved: {error}"
                );
            }
            return Ok(Err(problem));
        }
        let reading = caddyfile::read(&draft.after);
        let who = who.as_admin();
        self.run(move |db| {
            super::found::guard_gated(db, &reading)?;
            record_admin_change(
                db,
                now,
                &who,
                Event::SettingChanged,
                "Caddyfile",
                None,
                from,
            )
        })
        .await?;
        Ok(Ok(()))
    }
}

/// The addresses of the site at `address` before a change, and the ones in
/// the file after it that weren't there before.
fn moved_addresses(before: &str, after: &str, address: &str) -> Option<(Vec<String>, Vec<String>)> {
    let had = layout::sites(before).ok()?;
    let old = had
        .iter()
        .find(|site| site.address == address)?
        .addresses
        .clone();
    let new = layout::sites(after)
        .ok()?
        .into_iter()
        .flat_map(|site| site.addresses)
        .filter(|address| !had.iter().any(|site| site.addresses.contains(address)))
        .collect();
    Some((old, new))
}

/// A site's addresses as typed, with commas or spaces between them. Those it
/// has already (`now`) may be anything Caddy takes; a new one is a name, with
/// `http://`, `*.` or a port if need be. `None` if one of them isn't.
fn addresses(typed: &str, now: &[String]) -> Option<Vec<String>> {
    let mut all: Vec<String> = Vec::new();
    for word in typed.split([',', ' ', '\t', '\r', '\n']) {
        if word.is_empty() {
            continue;
        }
        let address = if now.iter().any(|had| had == word) {
            word.to_string()
        } else {
            new_address(word)?
        };
        if !all.contains(&address) {
            all.push(address);
        }
    }
    (!all.is_empty()).then_some(all)
}

fn new_address(word: &str) -> Option<String> {
    let word = word.to_ascii_lowercase();
    let (scheme, rest) = ["https://", "http://"]
        .into_iter()
        .find_map(|scheme| Some((scheme, word.strip_prefix(scheme)?)))
        .unwrap_or(("", &word));
    let rest = rest.trim_end_matches('/');
    let (host, port) = match rest.split_once(':') {
        None => (rest, String::new()),
        Some((host, port)) => {
            let port: u16 = port.parse().ok().filter(|port| *port > 0)?;
            (host, format!(":{port}"))
        }
    };
    let (any, name) = host
        .strip_prefix("*.")
        .map_or(("", host), |name| ("*.", name));
    let name = crate::sites::check_address(name, None).ok()?;
    Some([scheme, any, &name, &port].concat())
}

/// Where a site sends visitors, as typed on a form. Checked like an app's:
/// never Caddy's own control address or Bottleship's port.
async fn place(typed: &str) -> Result<String, Problem> {
    let typed = typed.trim().to_ascii_lowercase();
    let to = typed
        .strip_prefix("http://")
        .unwrap_or(&typed)
        .trim_end_matches('/');
    if !super::is_plain_upstream(to)
        || crate::fetch::upstream_is_protected(to)
        || crate::fetch::upstream_reaches_protected(to).await
    {
        return Err(Problem::BadPlace);
    }
    Ok(to.to_string())
}

/// Writes over the file where it is, rather than putting a new one in its
/// place: a container may have just this one file mounted, and its owner and
/// permissions stay as they are. The old text is in the database by now.
async fn write_over(path: &Path, text: &str) -> Result<(), String> {
    let (path, text) = (path.to_path_buf(), text.to_string());
    tokio::task::spawn_blocking(move || {
        use std::io::Write as _;
        let mut file = std::fs::OpenOptions::new().write(true).open(&path)?;
        file.write_all(text.as_bytes())?;
        file.set_len(text.len() as u64)?;
        file.sync_all()?;
        if std::fs::read(&path)? != text.as_bytes() {
            return Err(std::io::Error::other("the file isn't what was written"));
        }
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

async fn unchanged(path: &Path, text: &str) -> bool {
    read_caddyfile(path).await.is_ok_and(|there| there == text)
}

/// Caddy's setup with what has no order put in one. Caddy sorts sites by
/// how exact their address is, and leaves equals in the file's order; for
/// sites with different plain names, that order means nothing.
fn in_one_order(mut config: Value) -> Value {
    if let Some(servers) = config
        .pointer_mut("/apps/http/servers")
        .and_then(Value::as_object_mut)
    {
        for server in servers.values_mut() {
            for at in ["/routes", "/errors/routes"] {
                if let Some(routes) = server.pointer_mut(at).and_then(Value::as_array_mut) {
                    sort_routes(routes);
                }
            }
            if let Some(skipped) = server
                .pointer_mut("/logs/skip_hosts")
                .and_then(Value::as_array_mut)
            {
                sort_values(skipped);
            }
        }
    }
    if let Some(names) = config
        .pointer_mut("/apps/tls/certificates/automate")
        .and_then(Value::as_array_mut)
    {
        sort_values(names);
    }
    if let Some(policies) = config
        .pointer_mut("/apps/tls/automation/policies")
        .and_then(Value::as_array_mut)
    {
        for policy in policies {
            if let Some(names) = policy.get_mut("subjects").and_then(Value::as_array_mut) {
                sort_values(names);
            }
        }
    }
    config
}

fn sort_values(values: &mut [Value]) {
    values.sort_by_cached_key(Value::to_string);
}

/// Sorts each run of routes that each end the search and are for plain
/// names no other in the run has: a visit can only ever match one of them.
fn sort_routes(routes: &mut [Value]) {
    let mut rest = routes;
    while !rest.is_empty() {
        let mut seen: Vec<String> = Vec::new();
        let mut run = 0;
        for route in rest.iter() {
            let Some(names) = plain_names(route) else {
                break;
            };
            if names.iter().any(|name| seen.contains(name)) {
                break;
            }
            seen.extend(names);
            run += 1;
        }
        let (sorting, after) = rest.split_at_mut(run.max(1));
        sort_values(sorting);
        rest = after;
    }
}

fn plain_names(route: &Value) -> Option<Vec<String>> {
    let [matcher] = route.get("match")?.as_array()?.as_slice() else {
        return None;
    };
    let matcher = matcher.as_object()?;
    if matcher.len() != 1 || route.get("terminal") != Some(&Value::Bool(true)) {
        return None;
    }
    matcher
        .get("host")?
        .as_array()?
        .iter()
        .map(|name| {
            let name = name.as_str()?.to_ascii_lowercase();
            (!name.contains(['*', '{'])).then_some(name)
        })
        .collect()
}

// ----- before and after -----------------------------------------------------

/// A line of a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compared<'a> {
    Same(&'a str),
    Gone(&'a str),
    New(&'a str),
    /// Lines left out because nothing near them changed.
    Skipped(usize),
}

impl Compared<'_> {
    /// What the line starts with.
    pub fn sign(&self) -> &'static str {
        match self {
            Self::Same(_) => "  ",
            Self::Gone(_) => "- ",
            Self::New(_) => "+ ",
            Self::Skipped(_) => "  …",
        }
    }
}

/// How many unchanged lines are shown around a change.
const AROUND: usize = 3;
/// How long the comparison looks for the shortest list of changes. Past it
/// the answer is still right, only longer than it could be.
const LOOK_FOR: std::time::Duration = std::time::Duration::from_millis(500);

/// The two files side by side, line by line.
pub fn compare<'a>(before: &'a str, after: &'a str) -> Vec<Compared<'a>> {
    let (old, new): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let mut all: Vec<Compared<'a>> = Vec::with_capacity(old.len().max(new.len()));
    let until = std::time::Instant::now() + LOOK_FOR;
    for step in
        similar::capture_diff_slices_deadline(similar::Algorithm::Myers, &old, &new, Some(until))
    {
        let (tag, was, is) = step.as_tag_tuple();
        if tag == similar::DiffTag::Equal {
            all.extend(old[was].iter().copied().map(Compared::Same));
        } else {
            all.extend(old[was].iter().copied().map(Compared::Gone));
            all.extend(new[is].iter().copied().map(Compared::New));
        }
    }

    let changed: Vec<usize> = all
        .iter()
        .enumerate()
        .filter(|(_, line)| !matches!(line, Compared::Same(_)))
        .map(|(at, _)| at)
        .collect();
    let mut out = Vec::new();
    let mut skipped = 0;
    let mut next = 0;
    for (at, line) in all.into_iter().enumerate() {
        while changed.get(next).is_some_and(|change| change + AROUND < at) {
            next += 1;
        }
        let near = changed
            .get(next)
            .is_some_and(|change| change.abs_diff(at) <= AROUND);
        if near {
            if skipped > 0 {
                out.push(Compared::Skipped(skipped));
                skipped = 0;
            }
            out.push(line);
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 {
        out.push(Compared::Skipped(skipped));
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn only_a_failed_save_that_left_the_old_file_forgets_the_new_addresses() {
        let said_no = AdminError::Refused("no".to_string());
        assert!(Problem::CouldNotWrite("full".to_string()).old_file_is_back());
        assert!(Problem::Caddy(said_no).old_file_is_back());
        // The new file may be the live one: a second app would come back.
        assert!(!Problem::CaddyUnsure("no answer".to_string()).old_file_is_back());
        assert!(!Problem::NotPutBack("read-only".to_string()).old_file_is_back());
    }

    #[test]
    fn a_change_of_addresses_says_which_are_old_and_which_new() {
        let before = "a.example.com, www.a.example.com {\n\trespond hi\n}\n\nb.example.com {\n\trespond hi\n}\n";
        let to = ["films.example.com".to_string(), "a.example.com".to_string()];
        let after = layout::set_addresses(before, "a.example.com", &to).unwrap();
        assert!(after.starts_with("films.example.com, a.example.com {\n"));
        assert_eq!(
            moved_addresses(before, &after, "a.example.com"),
            Some((
                vec!["a.example.com".to_string(), "www.a.example.com".to_string()],
                vec!["films.example.com".to_string()]
            ))
        );
        assert_eq!(moved_addresses(before, &after, "nobody.example.com"), None);
    }

    #[test]
    fn a_sites_addresses_are_read_as_typed() {
        let now = [":8080".to_string(), "{$HOME_NAME}".to_string()];
        let read = |typed: &str| addresses(typed, &now).map(|all| all.join(" "));
        for (typed, all) in [
            (
                "a.example.com,www.a.example.com",
                "a.example.com www.a.example.com",
            ),
            (" A.example.com ,  a.example.com/ ", "a.example.com"),
            (
                "http://a.example.com:8443 *.example.com",
                "http://a.example.com:8443 *.example.com",
            ),
            (
                ":8080, {$HOME_NAME}, b.example.com",
                ":8080 {$HOME_NAME} b.example.com",
            ),
        ] {
            assert_eq!(read(typed).as_deref(), Some(all), "{typed}");
        }
        for typed in [
            "",
            " , ",
            "a.example.com {",
            "{$OTHER}",
            ":80",
            "a.example.com:0",
            "a.example.com/x",
            "a",
        ] {
            assert_eq!(read(typed), None, "{typed}");
        }
    }

    #[test]
    fn the_comparison_shows_what_changed_and_a_little_around_it() {
        let before = "1\n2\n3\n4\n5\n6\n7\n8\n";
        let after = "1\n2\n3\n4\n5\nsix\n7\n8\n";
        use Compared::{Gone, New, Same, Skipped};
        assert_eq!(
            compare(before, after),
            [
                Skipped(2),
                Same("3"),
                Same("4"),
                Same("5"),
                Gone("6"),
                New("six"),
                Same("7"),
                Same("8")
            ]
        );
        assert_eq!(compare("a\n", "a\n"), [Skipped(1)]);
        assert_eq!(compare("", "a\n"), [New("a")]);
        assert_eq!(compare("a\n", ""), [Gone("a")]);
    }

    #[test]
    fn a_large_file_shows_its_few_changes_not_everything() {
        // More pairs of lines than the old comparison took on, with a change
        // at each end and one in the middle.
        let lines: Vec<String> = (0..6_000)
            .map(|at| format!("site{at}.example.com {{"))
            .collect();
        let mut changed = lines.clone();
        changed[0] = "first.example.com {".to_string();
        changed.remove(3_000);
        changed.push("last.example.com {".to_string());
        let (before, after) = (lines.join("\n"), changed.join("\n"));
        let shown = compare(&before, &after);
        let count = |sign: &str| shown.iter().filter(|line| line.sign() == sign).count();
        assert_eq!((count("- "), count("+ ")), (2, 2));
        assert!(shown.len() < 30, "{}", shown.len());
        // Every line is either shown or counted as left out.
        let same: usize = shown
            .iter()
            .map(|line| match line {
                Compared::Same(_) => 1,
                Compared::Skipped(lines) => *lines,
                _ => 0,
            })
            .sum();
        assert_eq!(same, 5_998);
    }

    #[test]
    fn two_files_with_nothing_in_common_are_shown_whole() {
        let many =
            |word: &str| -> String { (0..3_000).map(|at| format!("{word}{at}\n")).collect() };
        let (before, after) = (many("old"), many("new"));
        let shown = compare(&before, &after);
        assert_eq!(shown.len(), 6_000);
        assert!(shown.iter().all(|line| line.sign() != "  "));
    }

    fn route(host: &str, to: &str) -> Value {
        serde_json::json!({"match": [{"host": [host]}], "handle": [to], "terminal": true})
    }

    fn setup(routes: &[Value]) -> Value {
        in_one_order(serde_json::json!({"apps": {"http": {"servers": {"s": {"routes": routes}}}}}))
    }

    #[test]
    fn the_order_of_sites_matters_only_when_it_could() {
        let (a, b) = (route("a.com", "1"), route("b.com", "2"));
        assert_eq!(
            setup(&[a.clone(), b.clone()]),
            setup(&[b.clone(), a.clone()])
        );
        // The same name twice, a wildcard, or a site that isn't the end.
        let again = route("a.com", "3");
        assert_ne!(
            setup(&[a.clone(), again.clone()]),
            setup(&[again, a.clone()])
        );
        let any = route("*.com", "3");
        assert_ne!(setup(&[a.clone(), any.clone()]), setup(&[any, a.clone()]));
        let mut open = b;
        open["terminal"] = Value::Bool(false);
        assert_ne!(setup(&[a.clone(), open.clone()]), setup(&[open, a]));
    }
}
