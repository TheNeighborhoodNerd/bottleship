//! Finding and copying the files an import knows by name, below the one
//! folder the host gave for it (see [`ghostship_proto::import_files`]).
//!
//! Whoever can write in that folder is not trusted: every open goes from the
//! folder down with `openat2`, which refuses links and other mounts on the
//! whole way, and a file is copied only while it is still the one that was
//! found. Where the system doesn't have that call, nothing is opened.
//! Databases are only read, never opened with SQLite here.
//!
//! What was found, and copies, belong to one connection and go with it.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ghostship_proto::app_files::same_round;
use ghostship_proto::images::PAGE_BYTES;
use ghostship_proto::import_files::{
    ALLOWED_SECONDS, Act, Done, FOLDER, Found, KEEP_SECONDS, List, MAX_AN_HOUR, MAX_DEPTH,
    MAX_FOUND, MAX_IN_FOLDER, MAX_LOOKS, MAX_NAMES, MAX_PATH, MAX_PATHS, Part, SEARCH_SECONDS, Why,
    is_database, name_ok, problem,
};
use rustix::fs::{FileType, Mode, OFlags, ResolveFlags, Stat, StatVfsMountFlags};
use rustix::io::Errno;
use tokio::sync::Semaphore;

use crate::still::{JOURNAL_START, Look, PAUSE, TRIES, in_use, still};

/// Copies' own folder in Ghostship's data folder.
const COPIES: &str = "import-files";
/// Copies waiting to be read, for one connection.
const MAX_COPIES: usize = 2;
/// Numbers remembered for one connection.
const MAX_KEPT: usize = 4_000;
/// The start of a database's log, which says its round.
const LOG_START: usize = 32;
const HOUR: Duration = Duration::from_secs(60 * 60);
const MINUTE: Duration = Duration::from_secs(60);
const KEEP: Duration = Duration::from_secs(KEEP_SECONDS);
/// The file in the data folder that says when the time it is allowed for
/// began, in seconds since 1970.
const SINCE: &str = "import-since";
/// There while Ghostship is down after it was asked to stop.
const STOPPED: &str = "import-stopped";

/// What all connections share.
struct Host {
    folder: PathBuf,
    copies: PathBuf,
    started: Instant,
    /// How much of the allowed time had run before this start.
    before: Duration,
    /// One search or copy at a time. A disk that hangs can't be interrupted:
    /// the place stays taken until it is done, so nothing piles up behind it.
    one: Arc<Semaphore>,
    looked: Mutex<VecDeque<Instant>>,
    copied: Mutex<VecDeque<Instant>>,
    untried: Mutex<Untried>,
    must_be_read_only: bool,
}

/// Requests refused before any file was looked at. The host's log gets one
/// line a minute for them, so nobody can push out what was read.
#[derive(Default)]
struct Untried {
    said: Option<Instant>,
    /// Refused since that line.
    more: u32,
}

static HOST: OnceLock<Arc<Host>> = OnceLock::new();

/// For the start: removes copies a stop left behind. From here the time it
/// is allowed for runs, or goes on running: see [`already_run`].
pub fn begin(data: &Path, updated: bool) -> std::io::Result<()> {
    let before = already_run(data, updated);
    HOST.get_or_init(|| {
        Arc::new(Host {
            before,
            ..Host::new(Path::new(FOLDER), data)
        })
    });
    match std::fs::remove_dir_all(data.join(COPIES)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Ghostship was asked to stop: the next start by the host's own people
/// begins the time anew.
pub fn stopping(data: &Path) {
    if let Err(error) = std::fs::write(data.join(STOPPED), "") {
        eprintln!("Ghostship couldn't note that it was stopped: {error}");
    }
}

/// How much of the allowed time had run before this start. Only a start after
/// a proper stop begins it anew. One after a crash carries it on, and so
/// does one made by updating Ghostship, which Bottleship can ask for:
/// otherwise the folder could be kept open for ever from there.
fn already_run(data: &Path, updated: bool) -> Duration {
    let all = Duration::from_secs(ALLOWED_SECONDS);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let file = data.join(SINCE);
    // The note of a stop counts once.
    let stopped = std::fs::remove_file(data.join(STOPPED)).is_ok();
    let kept = std::fs::read_to_string(&file);
    let never = matches!(&kept, Err(error) if error.kind() == std::io::ErrorKind::NotFound);
    let (since, run) = if (stopped && !updated) || (never && !updated) {
        (now, Duration::ZERO)
    } else {
        // Missing after an update, unreadable, or in the future: run out.
        match kept.ok().and_then(|since| since.trim().parse::<u64>().ok()) {
            Some(since) if since <= now => return Duration::from_secs(now - since),
            _ => (0, all),
        }
    };
    if let Err(error) = std::fs::write(&file, since.to_string()) {
        eprintln!("Ghostship couldn't note when choosing files for Import began: {error}");
    }
    run
}

/// One connection's part in it. When this goes, so do its numbers and copies.
pub struct Connection(Arc<Open>);

/// What a request is answered with.
#[derive(Clone)]
pub struct Handle(Arc<Open>);

struct Open {
    host: Arc<Host>,
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    /// The connection has ended: nothing is kept any more.
    over: bool,
    found: HashMap<String, Known>,
    copies: HashMap<String, Copied>,
}

/// A found file, by the number Bottleship has for it.
#[derive(Debug, Clone)]
struct Known {
    list: List,
    path: String,
    device: u64,
    inode: u64,
    at: Instant,
}

struct Copied {
    folder: tempfile::TempDir,
    size: u64,
    log: Option<u64>,
    used: Instant,
}

/// The answer, and what the host's own log says of it: what was asked, and
/// how it ended.
pub struct Answered {
    pub done: Done,
    pub said: Option<(String, String)>,
}

impl Connection {
    pub fn new(data: &Path) -> Self {
        let host = HOST.get_or_init(|| Arc::new(Host::new(Path::new(FOLDER), data)));
        Self::on(Arc::clone(host))
    }

    fn on(host: Arc<Host>) -> Self {
        Self(Arc::new(Open {
            host,
            kept: Mutex::default(),
        }))
    }

    pub fn handle(&self) -> Handle {
        Handle(Arc::clone(&self.0))
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let mut kept = self.0.kept();
        *kept = Kept {
            over: true,
            ..Kept::default()
        };
    }
}

impl Handle {
    /// `allowed`: whether the host's own setting has the word.
    pub async fn answer(&self, act: Act, allowed: bool) -> Answered {
        if problem(&act).is_some() {
            return match act {
                Act::Copy { .. } => self.untried(what_copy(None), Why::Gone),
                _ => Answered {
                    done: Done::No { why: Why::Gone },
                    said: None,
                },
            };
        }
        match act {
            Act::Look { list } => {
                let what = format!("look for files to import ({})", list.word());
                let ready = match self.ready(allowed, false).await {
                    Ok(ready) => ready,
                    Err(why) => return self.untried(what, why),
                };
                let done = or_no(self.look(ready, list).await);
                let how = match &done {
                    Done::Found { files, .. } => format!("{} found", files.len()),
                    other => outcome(other),
                };
                Answered {
                    done,
                    said: Some((what, how)),
                }
            }
            Act::Copy { number } => {
                let Some(known) = self.0.known(&number) else {
                    return self.untried(what_copy(None), Why::Gone);
                };
                let what = what_copy(Some(&known.path));
                let ready = match self.ready(allowed, true).await {
                    Ok(ready) => ready,
                    Err(why) => return self.untried(what, why),
                };
                let done = or_no(self.copy(ready, known).await);
                Answered {
                    said: Some((what, outcome(&done))),
                    done,
                }
            }
            Act::Page { copy, part, offset } => Answered {
                done: or_no(self.page(&copy, part, offset).await),
                said: None,
            },
            Act::End { copy } => {
                self.0.kept().copies.remove(&copy);
                Answered {
                    done: Done::Ended,
                    said: None,
                }
            }
        }
    }

    /// The folder, open, and the one place for a search or copy, counted as
    /// one of this hour's.
    async fn ready(&self, allowed: bool, to_copy: bool) -> Result<Ready, Why> {
        let host = Arc::clone(&self.0.host);
        let place = Arc::clone(&host.one)
            .try_acquire_owned()
            .map_err(|_| Why::Busy)?;
        if to_copy && self.0.kept().copies.len() >= MAX_COPIES {
            return Err(Why::Busy);
        }
        let work = tokio::task::spawn_blocking(move || {
            let root = host.root(allowed)?;
            if to_copy {
                count_one(&host.copied, MAX_AN_HOUR)?;
            } else {
                count_one(&host.looked, MAX_LOOKS)?;
            }
            Ok(Ready { root, place })
        });
        tokio::time::timeout(Duration::from_secs(SEARCH_SECONDS), work)
            .await
            .map_err(|_| Why::Slow)?
            .map_err(|_| Why::Other)?
    }

    /// Refused before any file was looked at.
    fn untried(&self, what: String, why: Why) -> Answered {
        let done = Done::No { why };
        let said = self.0.host.say_untried().then(|| (what, outcome(&done)));
        Answered { done, said }
    }

    async fn look(&self, ready: Ready, list: List) -> Result<Done, Why> {
        let limit = Duration::from_secs(SEARCH_SECONDS);
        let work = tokio::task::spawn_blocking(move || {
            let Ready {
                root,
                place: _place,
            } = ready;
            Search::run(&root, list, Instant::now() + limit)
        });
        let search = tokio::time::timeout(limit + Duration::from_secs(2), work)
            .await
            .map_err(|_| Why::Slow)?
            .map_err(|_| Why::Other)?;
        self.0.remember(list, search)
    }

    async fn copy(&self, ready: Ready, known: Known) -> Result<Done, Why> {
        let host = Arc::clone(&self.0.host);
        // The place is given back once the copy is counted among the kept.
        let (copied, _place) = tokio::task::spawn_blocking(move || {
            let Ready { root, place } = ready;
            let folder = host.new_folder().map_err(|_| Why::NoRoom)?;
            let free = crate::images::free_bytes(folder.path()).ok_or(Why::NoRoom)?;
            let (size, log) = copy(&root, &known, folder.path(), free)?;
            let copied = Copied {
                folder,
                size,
                log,
                used: Instant::now(),
            };
            Ok((copied, place))
        })
        .await
        .map_err(|_| Why::Other)??;
        let name = number()?;
        let (size, log) = (copied.size, copied.log);
        {
            let mut kept = self.0.kept();
            // Ended meanwhile: the copy goes with this.
            if kept.over {
                return Err(Why::Gone);
            }
            kept.copies.insert(name.clone(), copied);
        }
        tokio::spawn(drop_when_idle(Arc::downgrade(&self.0), name.clone()));
        Ok(Done::Copied {
            copy: name,
            size,
            log,
        })
    }

    async fn page(&self, copy: &str, part: Part, offset: u64) -> Result<Done, Why> {
        let (path, size) = {
            let mut kept = self.0.kept();
            let copied = kept.copies.get_mut(copy).ok_or(Why::Gone)?;
            copied.used = Instant::now();
            let size = match part {
                Part::File => copied.size,
                Part::Log => copied.log.ok_or(Why::Gone)?,
            };
            (copied.folder.path().join(part_name(part)), size)
        };
        let page = tokio::task::spawn_blocking(move || {
            let mut file = File::open(path)?;
            file.seek(SeekFrom::Start(offset))?;
            let mut page = Vec::new();
            file.take(PAGE_BYTES as u64).read_to_end(&mut page)?;
            Ok::<_, std::io::Error>(page)
        })
        .await
        .map_err(|_| Why::Other)?
        .map_err(|_| Why::Gone)?;
        Ok(Done::Page {
            last: offset.saturating_add(page.len() as u64) >= size,
            data: ghostship_proto::terminal::encode(&page),
        })
    }
}

fn or_no(done: Result<Done, Why>) -> Done {
    done.unwrap_or_else(|why| Done::No { why })
}

/// Everything a search or copy needs before it starts.
struct Ready {
    root: Root,
    place: tokio::sync::OwnedSemaphorePermit,
}

/// Takes one of an hour's `most` places.
fn count_one(times: &Mutex<VecDeque<Instant>>, most: usize) -> Result<(), Why> {
    let mut times = times.lock().unwrap_or_else(PoisonError::into_inner);
    times.retain(|at| at.elapsed() < HOUR);
    if times.len() >= most {
        return Err(Why::TooMany);
    }
    times.push_back(Instant::now());
    Ok(())
}

/// A copy, for the log. Its path is made of names that may be shown.
fn what_copy(path: Option<&str>) -> String {
    match path {
        Some(path) => format!("copy {FOLDER}/{path}, to import it"),
        None => "copy a file it has no number for".to_string(),
    }
}

fn outcome(done: &Done) -> String {
    match done {
        Done::Copied { size, log, .. } => {
            format!("done ({} bytes)", size.saturating_add(log.unwrap_or(0)))
        }
        Done::No { why } => format!("refused ({})", why_said(*why)),
        _ => "done".to_string(),
    }
}

fn why_said(why: Why) -> &'static str {
    match why {
        Why::NotAllowed => "not allowed on this machine",
        Why::NoWord => "GHOSTSHIP_ALLOW doesn't have \"import_files\"",
        Why::NoFolder => "Ghostship has no folder for it",
        Why::Writable => "the folder isn't read only",
        Why::RanOut => "it was allowed for 24 hours after the start",
        Why::NoSafeWay => "this system can't open files safely enough",
        Why::Busy => "still busy with another one",
        Why::Slow => "the disk took too long",
        Why::TooMany => "too many this hour",
        Why::Gone => "it isn't there any more, or was found too long ago",
        Why::NotReadable => "Ghostship may not read it",
        Why::TooBig => "too big",
        Why::Changing => "its app kept writing to it",
        Why::NoRoom => "the copy couldn't be kept",
        Why::Other => "it didn't work",
    }
}

async fn drop_when_idle(open: Weak<Open>, copy: String) {
    loop {
        let wait = {
            let Some(open) = open.upgrade() else { return };
            let mut kept = open.kept();
            let Some(copied) = kept.copies.get(&copy) else {
                return;
            };
            let idle = copied.used.elapsed();
            if idle >= KEEP {
                kept.copies.remove(&copy);
                return;
            }
            KEEP - idle
        };
        tokio::time::sleep(wait).await;
    }
}

/// A new random number, as [`ghostship_proto::images::move_ok`] wants it.
fn number() -> Result<String, Why> {
    let bytes = ghostship_proto::random_bytes().map_err(|_| Why::Other)?;
    Ok(bytes
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

impl Open {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn known(&self, number: &str) -> Option<Known> {
        let kept = self.kept();
        kept.found
            .get(number)
            .filter(|known| known.at.elapsed() < KEEP)
            .cloned()
    }

    fn remember(&self, list: List, search: Search) -> Result<Done, Why> {
        let at = Instant::now();
        let mut files = Vec::new();
        let mut kept = self.kept();
        if kept.over {
            return Err(Why::Gone);
        }
        kept.found.retain(|_, known| known.at.elapsed() < KEEP);
        if kept.found.len() + search.found.len() > MAX_KEPT {
            kept.found.clear();
        }
        for seen in search.found {
            let number = number()?;
            files.push(Found {
                number: number.clone(),
                path: seen.path.clone(),
                size: seen.size,
                changed: seen.changed,
            });
            kept.found.insert(
                number,
                Known {
                    list,
                    path: seen.path,
                    device: seen.device,
                    inode: seen.inode,
                    at,
                },
            );
        }
        Ok(Done::Found {
            files,
            cut: search.cut,
            shut: search.shut,
        })
    }
}

impl Host {
    fn new(folder: &Path, data: &Path) -> Self {
        Self {
            folder: folder.to_path_buf(),
            copies: data.join(COPIES),
            started: Instant::now(),
            before: Duration::ZERO,
            one: Arc::new(Semaphore::new(1)),
            looked: Mutex::default(),
            copied: Mutex::default(),
            untried: Mutex::default(),
            must_be_read_only: true,
        }
    }

    /// The folder, if everything about it is as it has to be.
    fn root(&self, allowed: bool) -> Result<Root, Why> {
        let there = self.folder.symlink_metadata().is_ok();
        match (allowed, there) {
            (false, false) => return Err(Why::NotAllowed),
            (false, true) => return Err(Why::NoWord),
            (true, false) => return Err(Why::NoFolder),
            (true, true) => {}
        }
        if self.before.saturating_add(self.started.elapsed())
            >= Duration::from_secs(ALLOWED_SECONDS)
        {
            return Err(Why::RanOut);
        }
        let root = Root::open(&self.folder)?;
        if self.must_be_read_only && !root.read_only()? {
            return Err(Why::Writable);
        }
        Ok(root)
    }

    /// Whether a refusal gets its own line. If not it is counted, and said
    /// with the others when the minute is over.
    fn say_untried(self: &Arc<Self>) -> bool {
        let mut untried = self.untried.lock().unwrap_or_else(PoisonError::into_inner);
        let lately = untried.said.is_some_and(|at| at.elapsed() < MINUTE);
        if !lately && untried.more == 0 {
            untried.said = Some(Instant::now());
            return true;
        }
        untried.more = untried.more.saturating_add(1);
        if untried.more == 1 {
            let wait = untried
                .said
                .map_or(MINUTE, |at| MINUTE.saturating_sub(at.elapsed()));
            let host = Arc::clone(self);
            tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                eprintln!("{}", host.rest());
            });
        }
        false
    }

    /// The line for the ones that were only counted. The next minute starts
    /// with it.
    fn rest(&self) -> String {
        let mut untried = self.untried.lock().unwrap_or_else(PoisonError::into_inner);
        untried.said = Some(Instant::now());
        let more = std::mem::take(&mut untried.more);
        format!("Bottleship asked for more files to import in the last minute: {more} refused")
    }

    /// Only this account can look in it: a copy can hold passwords.
    fn new_folder(&self) -> std::io::Result<tempfile::TempDir> {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.copies)?;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(&self.copies)
    }
}

/// The folder the host gave, open.
struct Root(OwnedFd);

/// A file as it was found.
#[derive(Debug)]
struct Seen {
    path: String,
    size: u64,
    changed: i64,
    device: u64,
    inode: u64,
}

impl Root {
    fn open(folder: &Path) -> Result<Self, Why> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let root = rustix::fs::open(folder, flags, Mode::empty()).map_err(|error| match error {
            Errno::ACCESS | Errno::PERM => Why::NotReadable,
            Errno::NOENT | Errno::NOTDIR | Errno::LOOP => Why::NoFolder,
            _ => Why::Other,
        })?;
        let root = Self(root);
        // Whether the kernel, and what the container may ask of it, have the
        // call everything below depends on.
        match root.beneath(".", OFlags::PATH | OFlags::DIRECTORY) {
            Ok(_) => Ok(root),
            Err(_) => Err(Why::NoSafeWay),
        }
    }

    fn read_only(&self) -> Result<bool, Why> {
        let about = rustix::fs::fstatvfs(&self.0).map_err(|_| Why::Other)?;
        Ok(about.f_flag.contains(StatVfsMountFlags::RDONLY))
    }

    /// Opens a path below the folder: no links, no other mounts, no way up.
    fn beneath(&self, path: &str, flags: OFlags) -> Result<OwnedFd, Errno> {
        rustix::fs::openat2(
            self.0.as_fd(),
            path,
            flags | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH
                | ResolveFlags::NO_SYMLINKS
                | ResolveFlags::NO_MAGICLINKS
                | ResolveFlags::NO_XDEV,
        )
    }

    /// What is at `path`, without opening it: a pipe or a device only shows
    /// that it is one.
    fn about(&self, path: &str) -> Result<Stat, Errno> {
        rustix::fs::fstat(self.beneath(path, OFlags::PATH)?)
    }

    /// Opens an ordinary file, the same one `about` it was.
    fn file(&self, path: &str) -> Result<File, Why> {
        let about = self.about(path).map_err(why_not)?;
        if !ordinary(&about) {
            return Err(Why::Gone);
        }
        let file = self
            .beneath(path, OFlags::RDONLY | OFlags::NONBLOCK)
            .map_err(why_not)?;
        let opened = rustix::fs::fstat(&file).map_err(why_not)?;
        if !ordinary(&opened) || !same(&about, opened.st_dev, opened.st_ino) {
            return Err(Why::Gone);
        }
        Ok(File::from(file))
    }

    /// A database's log or journal; `None` when it has none.
    fn beside(&self, path: &str, ending: &str) -> Result<Option<File>, Why> {
        let path = [path, ending].concat();
        match self.about(&path) {
            Err(Errno::NOENT) => Ok(None),
            // Removed by its app since is none too; anything else odd there
            // isn't passed over: the copy would miss its newest changes.
            Ok(_) => match self.file(&path) {
                Err(Why::Gone) if self.about(&path).err() == Some(Errno::NOENT) => Ok(None),
                Err(_) => Err(Why::NotReadable),
                Ok(file) => Ok(Some(file)),
            },
            Err(_) => Err(Why::NotReadable),
        }
    }
}

fn why_not(error: Errno) -> Why {
    match error {
        Errno::ACCESS | Errno::PERM => Why::NotReadable,
        // Gone, a link now, or another mount.
        Errno::NOENT | Errno::NOTDIR | Errno::LOOP | Errno::XDEV | Errno::AGAIN => Why::Gone,
        _ => Why::NotReadable,
    }
}

/// A file with a second name can be somebody else's, put there to be read.
fn ordinary(about: &Stat) -> bool {
    FileType::from_raw_mode(about.st_mode) == FileType::RegularFile && about.st_nlink == 1
}

fn same(about: &Stat, device: u64, inode: u64) -> bool {
    about.st_dev == device && about.st_ino == inode
}

/// One search, the folders nearest to the given one first.
struct Search {
    list: List,
    until: Instant,
    names: usize,
    paths: usize,
    found: Vec<Seen>,
    /// A limit was reached.
    cut: bool,
    /// Ghostship may not look in a folder.
    shut: bool,
}

impl Search {
    fn run(root: &Root, list: List, until: Instant) -> Self {
        let mut search = Self {
            list,
            until,
            names: 0,
            paths: 0,
            found: Vec::new(),
            cut: false,
            shut: false,
        };
        let mut folders = VecDeque::from([Vec::new()]);
        while let Some(folder) = folders.pop_front() {
            if !search.folder(root, &folder, &mut folders) {
                search.cut = true;
                break;
            }
        }
        search
    }

    /// Looks through one folder; `false` when a limit ends the search.
    fn folder(
        &mut self,
        root: &Root,
        folder: &[String],
        folders: &mut VecDeque<Vec<String>>,
    ) -> bool {
        let place = if folder.is_empty() {
            ".".to_string()
        } else {
            folder.join("/")
        };
        let open = match root.beneath(&place, OFlags::RDONLY | OFlags::DIRECTORY) {
            Ok(open) => open,
            Err(Errno::ACCESS | Errno::PERM) => {
                self.shut = true;
                return true;
            }
            // Another mount, or gone since.
            Err(_) => return true,
        };
        let Some(names) = self.names(open) else {
            return false;
        };
        for (name, kind) in names {
            if Instant::now() >= self.until {
                return false;
            }
            let path: Vec<String> = folder.iter().cloned().chain([name]).collect();
            let kind = if kind == FileType::Unknown {
                match root.about(&path.join("/")) {
                    Ok(about) => FileType::from_raw_mode(about.st_mode),
                    Err(_) => continue,
                }
            } else {
                kind
            };
            match kind {
                FileType::Directory if folder.len() < MAX_DEPTH => folders.push_back(path),
                FileType::RegularFile => {
                    let parts: Vec<&str> = path.iter().map(String::as_str).collect();
                    if self.list.knows(&parts) && !self.file(root, path.join("/")) {
                        return false;
                    }
                }
                _ => {}
            }
        }
        true
    }

    /// A folder's names that may be shown, in order; `None` when a limit
    /// ends the search.
    fn names(&mut self, folder: OwnedFd) -> Option<Vec<(String, FileType)>> {
        let mut names = Vec::new();
        let Ok(listing) = rustix::fs::Dir::new(folder) else {
            self.shut = true;
            return Some(names);
        };
        let mut here = 0;
        for entry in listing {
            let Ok(entry) = entry else {
                self.cut = true;
                break;
            };
            if matches!(entry.file_name().to_bytes(), b"." | b"..") {
                continue;
            }
            if self.names == MAX_NAMES || Instant::now() >= self.until {
                return None;
            }
            if here == MAX_IN_FOLDER {
                self.cut = true;
                break;
            }
            self.names += 1;
            here += 1;
            if let Ok(name) = entry.file_name().to_str()
                && name_ok(name)
            {
                names.push((name.to_string(), entry.file_type()));
            }
        }
        names.sort_by(|one, other| one.0.cmp(&other.0));
        Some(names)
    }

    /// Lists a file; `false` when there is no more room.
    fn file(&mut self, root: &Root, path: String) -> bool {
        if path.len() > MAX_PATH {
            self.cut = true;
            return true;
        }
        let Ok(about) = root.about(&path) else {
            return true;
        };
        if !ordinary(&about) {
            return true;
        }
        if self.found.len() == MAX_FOUND || self.paths + path.len() > MAX_PATHS {
            return false;
        }
        self.paths += path.len();
        self.found.push(Seen {
            path,
            size: u64::try_from(about.st_size).unwrap_or(0),
            changed: about.st_mtime,
            device: about.st_dev,
            inode: about.st_ino,
        });
        true
    }
}

fn part_name(part: Part) -> &'static str {
    match part {
        Part::File => "file",
        Part::Log => "log",
    }
}

/// When a file was last written, and a database's own count of its changes.
type Written = (i64, i64, [u8; 4]);

/// Copies a found file, all of it read from the one file that was opened;
/// again if its app wrote to it meanwhile. Its size, and that of its log.
/// `free`: the room where the copy goes; without enough nothing is written.
fn copy(root: &Root, known: &Known, into: &Path, free: u64) -> Result<(u64, Option<u64>), Why> {
    let file = root.file(&known.path)?;
    let opened = rustix::fs::fstat(&file).map_err(why_not)?;
    if !same(&opened, known.device, known.inode) {
        return Err(Why::Gone);
    }
    let most = known.list.most(&known.path);
    let database = is_database(&known.path);
    let size_of = |file: &File| {
        let about = rustix::fs::fstat(file).map_err(why_not)?;
        Ok::<_, Why>(u64::try_from(about.st_size).unwrap_or(0))
    };
    let mut needed = size_of(&file)?;
    if database && let Some(log) = root.beside(&known.path, "-wal")? {
        needed = needed.saturating_add(size_of(&log)?);
    }
    // Together, before anything is written: the import takes no more.
    if needed > most {
        return Err(Why::TooBig);
    }
    if !crate::images::room_for(free, needed) {
        return Err(Why::NoRoom);
    }
    for again in 0..TRIES {
        if again > 0 {
            std::thread::sleep(PAUSE);
        }
        let before = look(root, known, &file, database)?;
        if before.size > most {
            return Err(Why::TooBig);
        }
        if !database {
            let size = write(&file, &into.join(part_name(Part::File)), most)?;
            if still(&before, &look(root, known, &file, database)?) {
                return Ok((size, None));
            }
            continue;
        }
        let start = match root.beside(&known.path, "-wal")? {
            Some(log) => log_start(&log)?,
            None => None,
        };
        let size = write(&file, &into.join(part_name(Part::File)), most)?;
        let to = into.join(part_name(Part::Log));
        let (log, end) = match root.beside(&known.path, "-wal")? {
            // Together under the limit.
            Some(log) => (
                Some(write(&log, &to, most.saturating_sub(size))?),
                log_start(&File::open(&to).map_err(|_| Why::NoRoom)?)?,
            ),
            None => (None, None),
        };
        let after = look(root, known, &file, database)?;
        if still(&before, &after) && same_round(start.as_deref(), end.as_deref()) {
            // SQLite empties its log when it is done with it.
            return Ok((size, log.filter(|_| end.is_some())));
        }
    }
    Err(Why::Changing)
}

fn look(root: &Root, known: &Known, file: &File, database: bool) -> Result<Look<Written>, Why> {
    // The journal first: one that ends after this has changed the file.
    let journal = if database {
        match root.beside(&known.path, "-journal")? {
            Some(journal) => in_use(&start_of(&journal, 0, JOURNAL_START)?),
            None => false,
        }
    } else {
        false
    };
    let log = database && root.beside(&known.path, "-wal")?.is_some();
    let about = rustix::fs::fstat(file).map_err(why_not)?;
    let mut count = [0; 4];
    if database && let Ok(bytes) = <[u8; 4]>::try_from(start_of(file, 24, 4)?) {
        count = bytes;
    }
    Ok(Look {
        size: u64::try_from(about.st_size).unwrap_or(0),
        #[allow(clippy::useless_conversion, clippy::unnecessary_fallible_conversions)]
        modified: (
            about.st_mtime,
            i64::try_from(about.st_mtime_nsec).unwrap_or(0),
            count,
        ),
        log,
        journal,
    })
}

/// Up to `most` bytes of a file, from `offset` on.
fn start_of(file: &File, offset: u64, most: usize) -> Result<Vec<u8>, Why> {
    let mut file = file;
    let mut start = Vec::new();
    file.seek(SeekFrom::Start(offset))
        .and_then(|_| file.take(most as u64).read_to_end(&mut start))
        .map_err(|_| Why::NotReadable)?;
    Ok(start)
}

fn log_start(log: &File) -> Result<Option<Vec<u8>>, Why> {
    let start = start_of(log, 0, LOG_START)?;
    Ok((start.len() == LOG_START).then_some(start))
}

/// Copies an open file, stopping at `most` even if it grows meanwhile.
fn write(from: &File, to: &Path, most: u64) -> Result<u64, Why> {
    let mut from = from;
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(to)
        .map_err(|_| Why::NoRoom)?;
    from.seek(SeekFrom::Start(0))
        .map_err(|_| Why::NotReadable)?;
    let size = std::io::copy(&mut from.take(most.saturating_add(1)), &mut out).map_err(
        |error| match error.kind() {
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => Why::NoRoom,
            _ => Why::NotReadable,
        },
    )?;
    if size > most {
        return Err(Why::TooBig);
    }
    Ok(size)
}

#[cfg(test)]
#[path = "import_files_tests.rs"]
mod tests;
