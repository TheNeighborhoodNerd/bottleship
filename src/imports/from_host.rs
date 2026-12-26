//! An app's own file, brought from the host it runs on by that host's
//! Ghostship (2026-12-17), so nobody has to find it and carry it to
//! their own computer first. See [`ghostship_proto::app_files`].
//!
//! The copy is kept in a folder of its own in Bottleship's data folder,
//! which goes when [`Copied`] is dropped, and the host drops its own copy as
//! soon as it has been read.
//!
//! A database is copied while its app runs. SQLite then keeps the newest
//! changes in a log beside it, and now and then writes them into the
//! database. So the log is copied before and after: if both are of the same
//! round (the same salts, bytes 16 to 24 of its header), every page the
//! database may have been missing or halfway through is in the second log
//! too, and SQLite puts the two together. Otherwise it is copied again.
//! An app that keeps no such log writes into the database itself: there the
//! host makes sure nothing was written meanwhile (`ghostship_engine::still`).

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use ghostship_proto::app_files::{App, MAX_BYTES, Part, same_round};
use ghostship_proto::images::PAGE_BYTES;

use super::tar::first_file;
use crate::machines::{Answer, Hub};

/// How often a database that changed under the copy is tried.
const TRIES: usize = 3;
/// Pages asked for at once.
const AT_ONCE: usize = 4;
/// What a copy's folder is called, for [`clear_older`].
const FOLDER: &str = "import-";
/// A tar file around it.
const AROUND: u64 = 64 * 1024;

/// A copy, deleted with this.
pub struct Copied {
    folder: tempfile::TempDir,
}

impl Copied {
    /// An empty folder for one. Only this account can open it: it can hold
    /// the app's passwords.
    pub(super) fn new(data_dir: &Path) -> std::io::Result<Self> {
        use std::os::unix::fs::PermissionsExt;
        clear_older(data_dir, Duration::from_secs(60 * 60));
        let folder = tempfile::Builder::new()
            .prefix(FOLDER)
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(data_dir)?;
        Ok(Self { folder })
    }
    pub(super) fn folder(&self) -> &Path {
        self.folder.path()
    }
    pub fn path(&self) -> PathBuf {
        self.folder.path().join("file")
    }
    /// The archive as it came: for Portainer, a folder of files.
    pub fn archive(&self) -> PathBuf {
        self.folder.path().join("file.tar")
    }
}

#[derive(Debug)]
pub enum Problem {
    /// What the host, or the way to it, said.
    Host(Answer),
    /// Why the host doesn't give the file ([`super::from_known`]).
    Refused(ghostship_proto::import_files::Why),
    /// The app has no such file there.
    Missing,
    /// It kept changing while it was copied.
    Busy,
    /// Bigger than its import takes ([`most`]); its size, if the host said.
    TooBig(Option<u64>),
    /// Not a file that can be read.
    Odd,
    /// Nobody waits for it any more ([`super::from_known`]).
    Left,
    Io(std::io::Error),
}

impl From<std::io::Error> for Problem {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<Answer> for Problem {
    fn from(answer: Answer) -> Self {
        if let Answer::Refused(why) = &answer
            && let Some(size) = ghostship_proto::app_files::said_too_big(why)
        {
            return Self::TooBig(size);
        }
        Self::Host(answer)
    }
}

/// The biggest file the import from `app` reads, uploaded or from a host;
/// for Portainer, its folder of stacks.
pub fn most(app: App) -> u64 {
    match app {
        App::UptimeKuma => MAX_BYTES.min(crate::uptime::kuma::MAX_DB_BYTES),
        App::Beszel => MAX_BYTES.min(super::beszel::MAX_BYTES),
        App::Portainer => MAX_BYTES,
        App::Homarr => crate::homepage::homarr_db::MAX_BYTES as u64,
        App::Homepage => crate::homepage::MAX_BYTES as u64,
        App::Dozzle => super::dozzle::MAX_BYTES as u64,
        App::Caddy => crate::caddy::bring::MAX_BYTES as u64,
        App::Homelable => super::homelable::MAX_BYTES as u64,
    }
}

/// Copies an app's file here, if its import takes one that big.
pub async fn fetch(
    hub: &Hub,
    data_dir: &Path,
    machine: &str,
    container: &str,
    app: App,
) -> Result<Copied, Problem> {
    let copied = bring(hub, data_dir, machine, container, app).await?;
    if app != App::Portainer {
        let size = tokio::fs::metadata(copied.path()).await?.len();
        if size > most(app) {
            return Err(Problem::TooBig(Some(size)));
        }
    }
    Ok(copied)
}

async fn bring(
    hub: &Hub,
    data_dir: &Path,
    machine: &str,
    container: &str,
    app: App,
) -> Result<Copied, Problem> {
    let copied = Copied::new(data_dir)?;
    let from = Source {
        hub,
        machine,
        container,
        app,
        into: copied.folder.path(),
    };
    if !app.is_database() {
        if !from.part(Part::File, "file", false).await? {
            return Err(Problem::Missing);
        }
        if app != App::Portainer {
            unpack(copied.folder.path().to_path_buf(), "file").await?;
        }
        return Ok(copied);
    }
    for _ in 0..TRIES {
        let before = from.log_start("before").await?;
        if !from.part(Part::File, "file", false).await? {
            return Err(Problem::Missing);
        }
        let after = from.log("file-wal").await?;
        if !same_round(before.as_deref(), after.as_deref()) {
            continue;
        }
        let into = copied.folder.path().to_path_buf();
        unpack(into.clone(), "file").await?;
        let whole = tokio::task::spawn_blocking(move || put_together(&into.join("file")))
            .await
            .map_err(|_| Problem::Odd)?;
        if whole {
            return Ok(copied);
        }
    }
    Err(Problem::Busy)
}

struct Source<'a> {
    hub: &'a Hub,
    machine: &'a str,
    container: &'a str,
    app: App,
    into: &'a Path,
}

/// A copy on the host. Dropped before its end, because whoever asked for the
/// import went away or something failed, it still has the host remove it.
struct OnHost {
    hub: Hub,
    machine: String,
    copy: String,
    /// The host's answer to making it, until it is there.
    starting: Option<tokio::task::JoinHandle<Result<Option<u64>, Answer>>>,
    ended: bool,
}

impl OnHost {
    /// In a task of its own: a copy that is dropped while it is being made
    /// can only be removed once it is there.
    fn start(from: &Source<'_>, part: Part, copy: &str) -> Self {
        let (hub, app) = (from.hub.clone(), from.app);
        let (machine, container) = (from.machine.to_string(), from.container.to_string());
        let name = copy.to_string();
        let starting = tokio::spawn(async move {
            hub.app_file_start(&machine, &container, app, part, &name)
                .await
        });
        Self {
            hub: from.hub.clone(),
            machine: from.machine.to_string(),
            copy: copy.to_string(),
            starting: Some(starting),
            ended: false,
        }
    }

    /// Its size once it is there, or `None` when there is no such file.
    async fn size(&mut self) -> Result<Option<u64>, Problem> {
        let Some(starting) = self.starting.as_mut() else {
            return Err(Problem::Odd);
        };
        let answer = starting.await;
        self.starting = None;
        Ok(answer.map_err(|_| Problem::Odd)??)
    }

    async fn end(mut self) {
        self.hub.app_file_end(&self.machine, &self.copy).await;
        self.ended = true;
    }
}

impl Drop for OnHost {
    fn drop(&mut self) {
        if self.ended {
            return;
        }
        // None while Bottleship itself is stopping: the host drops it later.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let (hub, starting) = (self.hub.clone(), self.starting.take());
        let machine = std::mem::take(&mut self.machine);
        let copy = std::mem::take(&mut self.copy);
        runtime.spawn(async move {
            if let Some(starting) = starting {
                let _ = starting.await;
            }
            hub.app_file_end(&machine, &copy).await;
        });
    }
}

impl Source<'_> {
    /// Copies one part to `name.tar`; whether the container has it.
    async fn part(&self, part: Part, name: &str, start_only: bool) -> Result<bool, Problem> {
        let copy = crate::auth::random_bytes::<16>()
            .map(|bytes| crate::auth::hex(&bytes))
            .map_err(|_| Problem::Odd)?;
        let mut on_host = OnHost::start(self, part, &copy);
        let Some(size) = on_host.size().await? else {
            on_host.ended = true;
            return Ok(false);
        };
        // Only the first page: enough for how a log begins.
        let size = if start_only {
            size.min(PAGE_BYTES as u64)
        } else {
            size
        };
        // Before any of it comes over. A database's log is counted with it
        // once the two are put together.
        let most = match part {
            Part::File => most(self.app),
            Part::Log => MAX_BYTES,
        };
        let read = if size > most + AROUND {
            Err(Problem::TooBig(Some(size)))
        } else {
            self.pages(&copy, size, name).await
        };
        on_host.end().await;
        read.map(|()| true)
    }

    /// A few pages are asked for at once: a long status history comes in
    /// thousands of them.
    async fn pages(&self, copy: &str, size: u64, name: &str) -> Result<(), Problem> {
        use tokio::io::AsyncWriteExt;
        let path = self.into.join([name, ".tar"].concat());
        let mut file = tokio::fs::File::create(path).await?;
        let whole = PAGE_BYTES as u64;
        let mut pages = futures_util::stream::iter(0..size.div_ceil(whole))
            .map(|number| self.page(copy, number * whole, size))
            .buffered(AT_ONCE);
        while let Some(page) = pages.next().await {
            file.write_all(&page?).await?;
        }
        file.flush().await?;
        Ok(())
    }

    /// The page at `offset`, as long as it should be.
    async fn page(&self, copy: &str, offset: u64, size: u64) -> Result<Vec<u8>, Problem> {
        let (page, _) = self.hub.app_file_page(self.machine, copy, offset).await?;
        let expected = (size - offset).min(PAGE_BYTES as u64);
        if page.len() as u64 == expected {
            Ok(page)
        } else {
            Err(Problem::Odd)
        }
    }

    /// The start of a database's log, or `None` when there is none.
    async fn log_start(&self, name: &str) -> Result<Option<Vec<u8>>, Problem> {
        if !self.part(Part::Log, name, true).await? {
            return Ok(None);
        }
        let path = self.into.join([name, ".tar"].concat());
        let page = tokio::fs::read(&path).await?;
        tokio::fs::remove_file(path).await?;
        // As much of the file as the page has; none if SQLite emptied it.
        let mut start = Vec::new();
        first_file(page.as_slice(), &mut start)?;
        Ok(start.get(..32).map(<[u8]>::to_vec))
    }

    /// Copies a database's log and unpacks it; the start of it, or `None`
    /// when there is none.
    async fn log(&self, name: &str) -> Result<Option<Vec<u8>>, Problem> {
        let path = self.into.join(name);
        let _ = tokio::fs::remove_file(&path).await;
        if !self.part(Part::Log, name, false).await? {
            return Ok(None);
        }
        unpack(self.into.to_path_buf(), name).await?;
        let start = tokio::task::spawn_blocking(move || {
            let mut start = Vec::new();
            std::fs::File::open(path)?
                .take(32)
                .read_to_end(&mut start)?;
            Ok::<_, std::io::Error>(start)
        })
        .await
        .map_err(|_| Problem::Odd)??;
        // SQLite empties it when it is done with it.
        Ok((start.len() == 32).then_some(start))
    }
}

/// Unpacks `name.tar`'s one file to `name`, and deletes the archive.
async fn unpack(folder: PathBuf, name: &str) -> Result<(), Problem> {
    let name = name.to_string();
    tokio::task::spawn_blocking(move || {
        let from = folder.join([&name, ".tar"].concat());
        let mut out = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(folder.join(&name))?;
        let found = first_file(
            std::io::BufReader::new(std::fs::File::open(&from)?),
            &mut out,
        )?;
        out.flush()?;
        std::fs::remove_file(from)?;
        found.map(|_| ()).ok_or(Problem::Odd)
    })
    .await
    .map_err(|_| Problem::Odd)?
}

/// Has SQLite put a database and its log together; whether the result is
/// whole. The file is somebody else's: the same care as an uploaded one.
pub(super) fn put_together(path: &Path) -> bool {
    crate::upload_db::put_log_in(path, Duration::from_secs(120)).unwrap_or(false)
}

/// Removes what a stop in the middle of an import left behind. For the
/// start, before anything can be importing.
pub fn clear_all(data_dir: &Path) {
    clear_older(data_dir, Duration::ZERO);
}

/// Copies' folders of at least this age.
fn clear_older(data_dir: &Path, least: Duration) {
    let Ok(entries) = std::fs::read_dir(data_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_string_lossy().starts_with(FOLDER);
        // A time from the future (a clock put back) counts as new.
        let age = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .unwrap_or_default();
        if ours
            && age >= least
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && let Err(error) = std::fs::remove_dir_all(entry.path())
        {
            eprintln!("Bottleship could not remove an old copy from its data folder: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_database_goes_only_with_a_log_of_the_same_round() {
        let log = |salt: u8| {
            let mut log = vec![0u8; 32];
            log[16..24].fill(salt);
            log
        };
        assert!(same_round(None, None));
        assert!(same_round(None, Some(&log(1))));
        assert!(same_round(Some(&log(1)), Some(&log(1))));
        assert!(!same_round(Some(&log(1)), Some(&log(2))));
        assert!(!same_round(Some(&log(1)), None));
    }

    #[test]
    fn changes_still_in_the_log_come_along() {
        let folder = tempfile::tempdir().unwrap();
        let (live, copy) = (folder.path().join("live"), folder.path().join("file"));
        let db = rusqlite::Connection::open(&live).unwrap();
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
             CREATE TABLE monitor (name TEXT); INSERT INTO monitor VALUES ('new')",
        )
        .unwrap();
        // As copied while the app has it open.
        std::fs::copy(&live, &copy).unwrap();
        std::fs::copy(
            folder.path().join("live-wal"),
            folder.path().join("file-wal"),
        )
        .unwrap();
        assert!(put_together(&copy));
        let there: String = crate::upload_db::open_upload(&copy, 1_000_000, Duration::from_secs(5))
            .unwrap()
            .query_row("SELECT name FROM monitor", [], |row| row.get(0))
            .unwrap();
        assert_eq!(there, "new");
        // Not a database at all.
        std::fs::write(&copy, "hello").unwrap();
        assert!(!put_together(&copy));
    }

    #[test]
    fn only_old_leftovers_are_cleared() {
        let folder = tempfile::tempdir().unwrap();
        let mine = folder.path().join("import-abc");
        std::fs::create_dir(&mine).unwrap();
        std::fs::write(folder.path().join("import-notes"), "a file").unwrap();
        std::fs::create_dir(folder.path().join("site-files")).unwrap();
        clear_older(folder.path(), Duration::from_secs(60 * 60));
        assert!(mine.is_dir(), "another import may be using it");
        clear_all(folder.path());
        assert!(!mine.exists(), "none can be at the start");
        assert!(folder.path().join("import-notes").exists());
        assert!(folder.path().join("site-files").exists());
    }
}
