//! Adding several hosts through Portainer (0.0.6): Portainer already reaches
//! them, so it is asked to download and start Ghostship on each, with a
//! pairing code of its own.
//!
//! The access token can control every host in Portainer. It is kept only in
//! memory, only while this goes on (15 minutes at most before "Add" is
//! pressed), and never written to the database, the activity log or an error.
//! A certificate the system doesn't trust is shown first; the token is sent
//! only once the admin says it is their Portainer.
//!
//! What fails is undone: Ghostship's container, its volume when this made it,
//! and the host here. A Ghostship that was there before is never touched.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

use super::{portainer_words as words, words as host_words};
use crate::auth::{AccountId, AdminSession, Event, record_admin_change};
use crate::db::Db;
use crate::fetch::{self, AppAddress, FetchError, Request};

/// How long a token waits for the admin to choose, and results stay readable.
const KEPT: Duration = Duration::from_secs(15 * 60);
/// The most hosts looked at.
const MAX_HOSTS: usize = 100;
const ASKED_AT_ONCE: usize = 8;
const ADDED_AT_ONCE: usize = 4;
/// The most places kept at once (each is small; this only bounds memory).
const MAX_VISITS: usize = 50;
const SHORT: Duration = Duration::from_secs(20);
/// A download on a slow line.
const DOWNLOAD: Duration = Duration::from_secs(15 * 60);
const PAIR_WAIT: Duration = Duration::from_secs(90);
/// A download's progress, line by line, can be long.
const MAX_PROGRESS: usize = 32 * 1024 * 1024;
const MAX_ANSWER: usize = 4 * 1024 * 1024;
/// The most disks given to one Ghostship.
const MAX_DISKS: usize = 24;
const CONTAINER: &str = "ghostship";
const VOLUME: &str = "ghostship-data";
/// The helper that reads the host's list of disks: Ghostship's own image has
/// no shell. This exact image and no other (busybox 1.37).
const HELPER: &str = "docker.io/library/busybox@sha256:5b0da975d434fb4475a57a353c505122dffbe8b066b7414a3a4391e20bc41028";
/// Prints, after one another, the mounts, the socket's group, whether
/// Podman starts containers again after a restart, and what the host has of
/// the things Ghostship can only look at, with their groups (#628), and which
/// of [`SYSTEM_FILES`] it has. `/h` is
/// the host's `/`, read-only.
const LOOK: &str = "cat /h/proc/1/mounts; echo ===; stat -c %g \"/h$1\"; echo ===; \
for d in default multi-user; do f=/h/etc/systemd/system/$d.target.wants/podman-restart.service; \
if [ -L $f ] || [ -e $f ]; then echo on; fi; done; echo ===; \
for p in /srv/suricata/log /var/log/journal \
/run/dbus/system_bus_socket; do if [ -e /h$p ]; then echo $p $(stat -c %g /h$p); fi; done; echo ===; \
for f in etc/machine-id etc/os-release etc/passwd; do if [ -e /h/$f ] || [ -L /h/$f ]; then echo $f; fi; done";

/// A Portainer and the token for it. Has no `Debug`, so the token can't end
/// up in a log.
pub struct Portainer {
    address: AppAddress,
    trusted: Option<Vec<u8>>,
    token: String,
}

/// Why Portainer couldn't be used, in words for the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Its certificate is its own: this fingerprint has to be confirmed.
    /// Nothing was sent.
    Certificate(Vec<u8>),
    Said(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostState {
    Ready,
    /// Paired with this Bottleship.
    Already,
    /// Has a container named ghostship that isn't one of ours.
    HasGhostship,
    NotReached,
    /// Rootless: its account's things can't be told from here.
    OwnUser,
    NotLinux,
}

/// A host in Portainer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    /// Portainer's number for it.
    pub id: i64,
    pub name: String,
    /// What the host calls itself, as its engine says.
    pub own_name: String,
    pub podman: bool,
    pub own_user: bool,
    pub selinux: bool,
    pub running: Option<u64>,
    pub state: HostState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Under way: what it is doing.
    Working(&'static str),
    Connected {
        disks: Vec<String>,
        /// Podman won't start it again after a restart of the host.
        needs_restart_service: bool,
    },
    Failed(String),
}

/// One ticked host and how far it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub running: Option<u64>,
    pub progress: Progress,
}

/// What the page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Certificate {
        address: String,
        fingerprint: Vec<u8>,
    },
    Choose(Vec<Host>),
    Rows {
        address: String,
        rows: Vec<Row>,
    },
}

enum Stage {
    Certificate(Portainer, Vec<u8>),
    Choose(Portainer, Vec<Host>),
    /// The token isn't here any more: only the work under way has it.
    Rows(Vec<Row>),
}

struct Visit {
    account: AccountId,
    /// As typed, for "Try again".
    typed: String,
    until: tokio::time::Instant,
    stage: Stage,
}

static VISITS: LazyLock<Mutex<HashMap<String, Visit>>> = LazyLock::new(Mutex::default);

fn visits() -> std::sync::MutexGuard<'static, HashMap<String, Visit>> {
    VISITS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps a visit under a new random id, and forgets it when its time is up,
/// whether or not anyone comes back.
fn keep(account: AccountId, typed: String, stage: Stage) -> Option<String> {
    let id = crate::auth::new_token().ok()?;
    let until = tokio::time::Instant::now() + KEPT;
    let mut all = visits();
    // One at a time each: an older one's token goes now.
    all.retain(|_, visit| visit.account != account || matches!(visit.stage, Stage::Rows(_)));
    if all.len() >= MAX_VISITS {
        return None;
    }
    all.insert(
        id.clone(),
        Visit {
            account,
            typed,
            until,
            stage,
        },
    );
    drop(all);
    forget_later(id.clone());
    Some(id)
}

fn forget_later(id: String) {
    tokio::spawn(async move {
        loop {
            let until = match visits().get(&id) {
                Some(visit) => visit.until,
                None => return,
            };
            if tokio::time::Instant::now() >= until {
                visits().remove(&id);
                return;
            }
            tokio::time::sleep_until(until).await;
        }
    });
}

/// What to show this admin for `id`; `None` once forgotten, or someone
/// else's.
pub fn shown(id: &str, account: AccountId) -> Option<Shown> {
    let all = visits();
    let visit = all.get(id).filter(|visit| visit.account == account)?;
    Some(match &visit.stage {
        Stage::Certificate(_, fingerprint) => Shown::Certificate {
            address: visit.typed.clone(),
            fingerprint: fingerprint.clone(),
        },
        Stage::Choose(_, hosts) => Shown::Choose(hosts.clone()),
        Stage::Rows(rows) => Shown::Rows {
            address: visit.typed.clone(),
            rows: rows.clone(),
        },
    })
}

/// Forgets the token of `id` now ("Back").
pub fn forget(id: &str, account: AccountId) {
    let mut all = visits();
    if all
        .get(id)
        .is_some_and(|visit| visit.account == account && !matches!(visit.stage, Stage::Rows(_)))
    {
        all.remove(id);
    }
}

/// Step 1: asks Portainer for its hosts. Gives the id of the next step.
pub async fn find(db: &Db, account: AccountId, typed: &str, token: &str) -> Result<String, String> {
    let address = AppAddress::parse_connection(typed).ok_or(words::ADDRESS_BAD)?;
    look_at(
        db,
        account,
        typed,
        Portainer {
            address,
            trusted: None,
            token: token.to_string(),
        },
    )
    .await
}

/// The admin says the certificate shown is their Portainer's.
pub async fn confirm(db: &Db, account: AccountId, id: &str) -> Result<String, String> {
    let taken = {
        let mut all = visits();
        let ours = all.get(id).is_some_and(|visit| {
            visit.account == account && matches!(visit.stage, Stage::Certificate(..))
        });
        if ours { all.remove(id) } else { None }
    };
    let Some(Visit {
        typed,
        stage: Stage::Certificate(mut portainer, fingerprint),
        ..
    }) = taken
    else {
        return Err(words::GONE.to_string());
    };
    portainer.trusted = Some(fingerprint);
    look_at(db, account, &typed, portainer).await
}

async fn look_at(
    db: &Db,
    account: AccountId,
    typed: &str,
    portainer: Portainer,
) -> Result<String, String> {
    let portainer = Arc::new(portainer);
    let found = hosts(db, &portainer).await;
    // Every asker is done by now, so this is the only one left.
    let portainer = Arc::into_inner(portainer).ok_or(words::STOPPED)?;
    let stage = match found {
        Ok(hosts) => Stage::Choose(portainer, hosts),
        Err(Refused::Certificate(fingerprint)) => Stage::Certificate(portainer, fingerprint),
        Err(Refused::Said(why)) => return Err(why),
    };
    keep(account, typed.to_string(), stage).ok_or_else(|| words::STOPPED.to_string())
}

impl Portainer {
    async fn ask(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        wait: Duration,
        max: usize,
    ) -> Result<(u16, hyper::body::Bytes), FetchError> {
        let body = body.map(Value::to_string);
        fetch::send_long(
            &self.address,
            &Request {
                method,
                path,
                headers: &[("X-API-Key", &self.token)],
                json: body.as_deref(),
                form: None,
            },
            self.trusted.as_deref(),
            wait,
            max,
        )
        .await
    }

    /// One short question to a host's Docker or Podman.
    async fn docker(
        &self,
        host: i64,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String> {
        let path = format!("/api/endpoints/{host}/docker{path}");
        let (status, bytes) = self
            .ask(method, &path, body, SHORT, MAX_ANSWER)
            .await
            .map_err(|error| error.to_string())?;
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }

    /// [`Self::docker`], where only a good answer will do.
    async fn docker_ok(
        &self,
        host: i64,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        let (status, answer) = self.docker(host, method, path, body).await?;
        if (200..300).contains(&status) || status == 304 {
            Ok(answer)
        } else {
            Err(reason(&answer).unwrap_or_else(|| words::answered(status)))
        }
    }

    async fn has(&self, host: i64, path: &str) -> bool {
        matches!(self.docker(host, "GET", path, None).await, Ok((200, _)))
    }

    /// Downloads an image. The answer is 200 before the download is done;
    /// a failure is a line in it.
    async fn pull(&self, host: i64, image: &str) -> Result<(), String> {
        let (name, tag) = image
            .split_once('@')
            .or_else(|| image.rsplit_once(':'))
            .unwrap_or((image, "latest"));
        let path = format!(
            "/api/endpoints/{host}/docker/images/create?fromImage={name}&tag={}",
            tag.replace(':', "%3A")
        );
        let (status, bytes) = self
            .ask("POST", &path, None, DOWNLOAD, MAX_PROGRESS)
            .await
            .map_err(|error| error.to_string())?;
        let failed = bytes
            .split(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
            .find_map(|line| {
                line.get("error")
                    .and_then(Value::as_str)
                    .filter(|error| !error.is_empty())
                    .map(short)
            });
        match failed {
            Some(why) => Err(why),
            None if status == 200 => Ok(()),
            None => Err(serde_json::from_slice(&bytes)
                .ok()
                .and_then(|answer| reason(&answer))
                .unwrap_or_else(|| words::answered(status))),
        }
    }

    /// What a container printed.
    async fn output(&self, host: i64, container: &str) -> Result<String, String> {
        let path = format!(
            "/api/endpoints/{host}/docker/containers/{container}/logs?stdout=1&stderr=1&tail=2000"
        );
        let (status, bytes) = self
            .ask("GET", &path, None, SHORT, MAX_ANSWER)
            .await
            .map_err(|error| error.to_string())?;
        if status == 200 {
            Ok(unframed(&bytes))
        } else {
            Err(words::answered(status))
        }
    }
}

/// Docker's and Portainer's own reason, on one line.
fn reason(answer: &Value) -> Option<String> {
    ["message", "details", "cause"]
        .iter()
        .filter_map(|key| answer.get(key).and_then(Value::as_str))
        .find(|text| !text.trim().is_empty())
        .map(short)
}

fn short(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(300)
        .collect();
    line.trim().trim_end_matches('.').to_string()
}

/// Docker's log answer: each piece after 8 bytes that say where it was
/// written and how long it is. Anything else is taken as it is.
fn unframed(mut bytes: &[u8]) -> String {
    let mut text = Vec::new();
    while let Some((head, rest)) = bytes.split_first_chunk::<8>() {
        let [stream, 0, 0, 0, a, b, c, d] = *head else {
            break;
        };
        if stream > 2 {
            break;
        }
        let long = usize::try_from(u32::from_be_bytes([a, b, c, d])).unwrap_or(usize::MAX);
        let (piece, after) = rest.split_at(long.min(rest.len()));
        text.extend_from_slice(piece);
        bytes = after;
    }
    text.extend_from_slice(bytes);
    String::from_utf8_lossy(&text).into_owned()
}

/// Portainer's hosts, each asked what it is.
async fn hosts(db: &Db, portainer: &Arc<Portainer>) -> Result<Vec<Host>, Refused> {
    let asked = portainer
        .ask("GET", "/api/endpoints", None, SHORT, MAX_ANSWER)
        .await;
    let (status, bytes) = match asked {
        Ok(answer) => answer,
        Err(FetchError::Unreachable(why))
            if portainer.address.secure
                && portainer.trusted.is_none()
                && why.starts_with("TLS:") =>
        {
            return Err(match fetch::certificate_of(&portainer.address).await {
                Ok(fingerprint) => Refused::Certificate(fingerprint),
                Err(error) => Refused::Said(words::unreachable(&error.to_string())),
            });
        }
        Err(error) => return Err(Refused::Said(words::unreachable(&error.to_string()))),
    };
    if status == 401 || status == 403 {
        return Err(Refused::Said(words::TOKEN_REFUSED.to_string()));
    }
    let list: Vec<Value> = (status == 200)
        .then(|| serde_json::from_slice(&bytes).ok())
        .flatten()
        .ok_or_else(|| Refused::Said(words::NOT_PORTAINER.to_string()))?;
    let known: HashSet<String> = db
        .read(super::list)
        .await
        .map_err(|error| {
            crate::web::log_problem(&error);
            Refused::Said(words::OLD_CODE.to_string())
        })?
        .into_iter()
        .filter(|machine| machine.paired)
        .flat_map(|machine| [machine.hostname, machine.name])
        .map(|name| name.to_lowercase())
        .filter(|name| !name.is_empty())
        .collect();
    let known = Arc::new(known);
    let gate = Arc::new(tokio::sync::Semaphore::new(ASKED_AT_ONCE));
    let mut asking = tokio::task::JoinSet::new();
    for (place, one) in list
        .into_iter()
        .filter(runs_containers)
        .take(MAX_HOSTS)
        .enumerate()
    {
        let (portainer, known, gate) = (portainer.clone(), known.clone(), gate.clone());
        asking.spawn(async move {
            let _turn = gate.acquire_owned().await;
            (place, host(&portainer, &one, &known).await)
        });
    }
    let mut found = Vec::new();
    while let Some(done) = asking.join_next().await {
        if let Ok((place, Some(host))) = done {
            found.push((place, host));
        }
    }
    found.sort_by_key(|(place, _)| *place);
    Ok(found.into_iter().map(|(_, host)| host).collect())
}

/// Docker and Podman (1: the socket, 2: an agent, 4: an edge agent), not
/// Kubernetes or Azure.
fn runs_containers(endpoint: &Value) -> bool {
    matches!(endpoint["Type"].as_i64(), Some(1 | 2 | 4))
}

async fn host(portainer: &Portainer, endpoint: &Value, known: &HashSet<String>) -> Option<Host> {
    let id = endpoint["Id"].as_i64()?;
    let given = endpoint["Name"].as_str().unwrap_or_default();
    let mut host = Host {
        id,
        name: name_for(given, ""),
        own_name: String::new(),
        podman: endpoint["ContainerEngine"].as_str() == Some("podman"),
        own_user: false,
        selinux: false,
        running: None,
        state: HostState::NotReached,
    };
    let Ok((200, info)) = portainer.docker(id, "GET", "/info", None).await else {
        return Some(host);
    };
    let own_name = info["Name"].as_str().unwrap_or_default();
    host.name = name_for(given, own_name);
    host.own_name = own_name.to_string();
    host.running = info["ContainersRunning"].as_u64();
    let options: Vec<&str> = info["SecurityOptions"]
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    host.own_user = options.iter().any(|option| option.contains("rootless"));
    host.selinux = options.iter().any(|option| option.contains("selinux"));
    if !host.podman {
        // An older Portainer doesn't say; the engine does.
        host.podman = portainer
            .docker(id, "GET", "/version", None)
            .await
            .is_ok_and(|(_, version)| {
                version["Components"].as_array().is_some_and(|parts| {
                    parts.iter().any(|part| {
                        part["Name"]
                            .as_str()
                            .is_some_and(|name| name.contains("Podman"))
                    })
                })
            });
    }
    let has_ghostship = portainer
        .has(id, &format!("/containers/{CONTAINER}/json"))
        .await;
    // Its own name says so; or it runs Ghostship and we have a host by the name
    // Portainer gives it (Ghostship can't always read the host's own name).
    host.state = if known.contains(&own_name.to_lowercase())
        || (has_ghostship && known.contains(&host.name.to_lowercase()))
    {
        HostState::Already
    } else if info["OSType"].as_str().is_some_and(|os| os != "linux") {
        HostState::NotLinux
    } else if host.own_user {
        HostState::OwnUser
    } else if has_ghostship {
        HostState::HasGhostship
    } else {
        HostState::Ready
    };
    Some(host)
}

/// Portainer calls its own host "local": the host's own name says more.
fn name_for(given: &str, own: &str) -> String {
    let given = given.trim();
    let name = if (given.is_empty() || given.eq_ignore_ascii_case("local")) && !own.is_empty() {
        own
    } else {
        given
    };
    name.chars().filter(|c| !c.is_control()).take(60).collect()
}

/// Who asked, for the activity log.
#[derive(Clone)]
pub struct Asker {
    pub admin: AdminSession,
    pub from: IpAddr,
}

/// Step 2's answer: starts adding the ticked hosts. False when the token is
/// forgotten, or none of them can be added.
pub fn add(db: &Db, asker: Asker, id: &str, ticked: &[i64], ours: &str, allow: &str) -> bool {
    let (portainer, picked) = {
        let mut all = visits();
        let Some(visit) = all
            .get_mut(id)
            .filter(|visit| visit.account == asker.admin.account_id())
        else {
            return false;
        };
        let Stage::Choose(_, hosts) = &visit.stage else {
            return false;
        };
        let picked: Vec<Host> = hosts
            .iter()
            .filter(|host| host.state == HostState::Ready && ticked.contains(&host.id))
            .cloned()
            .collect();
        if picked.is_empty() {
            return false;
        }
        let rows = picked
            .iter()
            .map(|host| Row {
                name: host.name.clone(),
                running: host.running,
                progress: Progress::Working(words::STAGE_WAITING),
            })
            .collect();
        let Stage::Choose(portainer, _) = std::mem::replace(&mut visit.stage, Stage::Rows(rows))
        else {
            return false;
        };
        // Long enough for the slowest; shortened when all are done.
        visit.until = tokio::time::Instant::now() + 4 * DOWNLOAD;
        (Arc::new(portainer), picked)
    };
    let job = Arc::new(Job {
        db: db.clone(),
        asker,
        portainer,
        id: id.to_string(),
        ours: ours.to_string(),
        allow: allow.to_string(),
    });
    tokio::spawn(async move {
        let gate = Arc::new(tokio::sync::Semaphore::new(ADDED_AT_ONCE));
        let mut adding = tokio::task::JoinSet::new();
        for (row, host) in picked.into_iter().enumerate() {
            let (job, gate) = (job.clone(), gate.clone());
            adding.spawn(async move {
                let _turn = gate.acquire_owned().await;
                let done = job.one(row, &host).await;
                job.say(row, done);
            });
        }
        while adding.join_next().await.is_some() {}
        job.finish();
        // The last holder of the token goes here.
    });
    true
}

struct Job {
    db: Db,
    asker: Asker,
    portainer: Arc<Portainer>,
    id: String,
    /// Bottleship's address, as the hosts reach it.
    ours: String,
    allow: String,
}

/// What the helper found on a host.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Look {
    disks: Vec<(String, String)>,
    socket_group: u32,
    restarts: bool,
    /// Folders and sockets the host has ([`WATCHED`]), and their groups.
    there: Vec<(&'static str, u32)>,
    system: Vec<&'static str>,
}

/// These stand for the system disk, as in `host_file`: the ones the host
/// has, or the engine wouldn't start Ghostship.
const SYSTEM_FILES: [&str; 3] = ["etc/machine-id", "etc/os-release", "etc/passwd"];

/// What Ghostship is given where the host has it, and where it goes, as in
/// `host_file`.
const WATCHED: [(&str, &str); 3] = [
    ("/srv/suricata/log", "/suricata:ro"),
    ("/var/log/journal", "/journal:ro"),
    (BUS, BUS),
];
const BUS: &str = "/run/dbus/system_bus_socket";

impl Job {
    fn say(&self, row: usize, progress: Progress) {
        if let Some(Visit {
            stage: Stage::Rows(rows),
            ..
        }) = visits().get_mut(&self.id)
            && let Some(row) = rows.get_mut(row)
        {
            row.progress = progress;
        }
    }

    fn finish(&self) {
        let mut all = visits();
        if let Some(visit) = all.get_mut(&self.id) {
            visit.until = tokio::time::Instant::now() + KEPT;
            if let Stage::Rows(rows) = &mut visit.stage {
                // One whose task fell over says so, not "working" for ever.
                for row in rows {
                    if matches!(row.progress, Progress::Working(_)) {
                        row.progress = Progress::Failed(words::STOPPED.to_string());
                    }
                }
            }
        }
        drop(all);
        forget_later(self.id.clone());
    }

    async fn one(&self, row: usize, host: &Host) -> Progress {
        match self.try_one(row, host).await {
            Ok(done) => done,
            Err(why) => Progress::Failed(why),
        }
    }

    async fn try_one(&self, row: usize, host: &Host) -> Result<Progress, String> {
        let image = host_words::image();
        self.say(row, Progress::Working(words::STAGE_DOWNLOAD));
        // A host that can't reach the internet may have been given the image.
        if let Err(why) = self.portainer.pull(host.id, image).await
            && !self
                .portainer
                .has(host.id, &format!("/images/{image}/json"))
                .await
        {
            return Err(words::because(words::DOWNLOAD_FAILED, &why));
        }
        self.say(row, Progress::Working(words::STAGE_DISKS));
        let look = self.look(host).await?;
        self.say(row, Progress::Working(words::STAGE_START));
        // Made only now: the code lasts 10 minutes, a download may not.
        let (machine, code) = self.add_here(&host.name).await?;
        let volume_was_there = self
            .portainer
            .has(host.id, &format!("/volumes/{VOLUME}"))
            .await;
        let config = ghostship(host, &look, image, &self.ours, &code, &self.allow);
        let made = self
            .portainer
            .docker_ok(
                host.id,
                "POST",
                &format!("/containers/create?name={CONTAINER}"),
                Some(&config),
            )
            .await;
        let container = match made.map(|answer| container_id(&answer)) {
            Ok(Some(id)) => id,
            Ok(None) => {
                self.remove_here(&machine).await;
                return Err(words::START_FAILED.to_string());
            }
            Err(why) => {
                self.remove_here(&machine).await;
                return Err(words::because(words::START_FAILED, &why));
            }
        };
        let ended = match self
            .portainer
            .docker_ok(
                host.id,
                "POST",
                &format!("/containers/{container}/start"),
                None,
            )
            .await
        {
            Err(why) => Err(words::because(words::START_FAILED, &why)),
            Ok(_) => {
                self.say(row, Progress::Working(words::STAGE_PAIR));
                match self.paired(&machine).await {
                    Some(disks) => Ok(disks),
                    None => {
                        let said = self
                            .portainer
                            .output(host.id, &container)
                            .await
                            .unwrap_or_default();
                        let said = said
                            .lines()
                            .rev()
                            .find(|line| !line.trim().is_empty())
                            .map(short)
                            .unwrap_or_default()
                            // Never a code, though this one is used up or gone.
                            .replace(&code, "…");
                        Err(words::not_connected(&self.ours, &said))
                    }
                }
            }
        };
        match ended {
            Ok(disks) => Ok(Progress::Connected {
                disks,
                needs_restart_service: host.podman && !look.restarts,
            }),
            Err(why) => {
                let gone = self.undo(host.id, &container, volume_was_there).await;
                self.remove_here(&machine).await;
                Err(if gone {
                    why
                } else {
                    format!("{why} {}", words::LEFT_BEHIND)
                })
            }
        }
    }

    /// Takes away what this put on the host; never a volume that was there.
    async fn undo(&self, host: i64, container: &str, volume_was_there: bool) -> bool {
        let gone = self
            .portainer
            .docker_ok(
                host,
                "DELETE",
                &format!("/containers/{container}?force=1"),
                None,
            )
            .await
            .is_ok();
        if gone && !volume_was_there {
            let _ = self
                .portainer
                .docker(host, "DELETE", &format!("/volumes/{VOLUME}"), None)
                .await;
        }
        gone
    }

    async fn look(&self, host: &Host) -> Result<Look, String> {
        let failed = |why: String| words::because(words::LOOK_FAILED, &why);
        let portainer = &self.portainer;
        let had_it = portainer
            .has(host.id, &format!("/images/{HELPER}/json"))
            .await;
        if !had_it {
            portainer.pull(host.id, HELPER).await.map_err(failed)?;
        }
        let looked = self.run_look(host).await;
        if !had_it {
            let _ = portainer
                .docker(host.id, "DELETE", &format!("/images/{HELPER}"), None)
                .await;
        }
        let said = looked.map_err(failed)?;
        parse_look(&said).ok_or_else(|| words::NO_SOCKET.to_string())
    }

    async fn run_look(&self, host: &Host) -> Result<String, String> {
        let portainer = &self.portainer;
        let made = portainer
            .docker_ok(
                host.id,
                "POST",
                "/containers/create",
                Some(&json!({
                    "Image": HELPER,
                    "Cmd": ["sh", "-c", LOOK, "sh", socket(host)],
                    "User": "0:0",
                    "NetworkDisabled": true,
                    "HostConfig": {
                        "NetworkMode": "none",
                        "Binds": ["/:/h:ro"],
                        "ReadonlyRootfs": true,
                        "CapDrop": ["ALL"],
                        "SecurityOpt": security(host),
                    },
                })),
            )
            .await?;
        let id = container_id(&made).ok_or_else(|| words::answered(200))?;
        let said = async {
            portainer
                .docker_ok(host.id, "POST", &format!("/containers/{id}/start"), None)
                .await?;
            portainer
                .docker_ok(host.id, "POST", &format!("/containers/{id}/wait"), None)
                .await?;
            portainer.output(host.id, &id).await
        }
        .await;
        let _ = portainer
            .docker(
                host.id,
                "DELETE",
                &format!("/containers/{id}?force=1&v=1"),
                None,
            )
            .await;
        said
    }

    /// Adds the host here, with its pairing code.
    async fn add_here(&self, name: &str) -> Result<(String, String), String> {
        let (name, asker) = (name.to_string(), self.asker.clone());
        let at = crate::web::now();
        let made = self
            .db
            .call(move |db| {
                let transaction = db.transaction()?;
                let made = super::add_by(&transaction, &name, Some(asker.admin.account_id()), at)?;
                if made.is_ok() {
                    record_admin_change(
                        &transaction,
                        at,
                        &asker.admin,
                        Event::SettingChanged,
                        host_words::LOG_SUBJECT,
                        Some(("", &name)),
                        asker.from,
                    )?;
                }
                transaction.commit()?;
                Ok::<_, rusqlite::Error>(made)
            })
            .await;
        match made {
            Ok(Ok((id, code))) => Ok((id, code.shown())),
            Ok(Err(super::AddRefused::TooMany)) => Err(host_words::TOO_MANY.to_string()),
            Ok(Err(_)) => Err(words::OLD_CODE.to_string()),
            Err(error) => {
                crate::web::log_problem(&error);
                Err(words::OLD_CODE.to_string())
            }
        }
    }

    async fn remove_here(&self, machine: &str) {
        let removed = super::Hub::new(self.db.clone()).remove(machine).await;
        let asker = self.asker.clone();
        let logged = match removed {
            Ok(Some(name)) => {
                self.db
                    .call(move |db| {
                        record_admin_change(
                            db,
                            crate::web::now(),
                            &asker.admin,
                            Event::SettingChanged,
                            host_words::LOG_SUBJECT,
                            Some((&name, "")),
                            asker.from,
                        )
                    })
                    .await
            }
            Ok(None) => return,
            Err(error) => Err(error),
        };
        if let Err(error) = logged {
            crate::web::log_problem(&error);
        }
    }

    /// The disks of its first reading, once it has paired and sent one.
    async fn paired(&self, machine: &str) -> Option<Vec<String>> {
        let ends = tokio::time::Instant::now() + PAIR_WAIT;
        let mut paired = false;
        while tokio::time::Instant::now() < ends {
            let id = machine.to_string();
            let found = self
                .db
                .read(move |db| {
                    Ok::<_, rusqlite::Error>((super::get(db, &id)?, super::latest(db, &id)?))
                })
                .await;
            if let Ok((Some(machine), reading)) = found {
                paired = machine.paired;
                if let (true, Some(reading)) = (paired, reading) {
                    let mut disks: Vec<String> =
                        reading.disks.into_iter().map(|disk| disk.name).collect();
                    // The system's own first, as it is everywhere else.
                    disks.sort_by_key(|name| name != "system");
                    return Some(disks);
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        // Paired but no reading yet: it is connected, and stays.
        paired.then(Vec::new)
    }
}

fn container_id(answer: &Value) -> Option<String> {
    answer["Id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(str::to_string)
}

fn socket(host: &Host) -> &'static str {
    if host.podman {
        "/run/podman/podman.sock"
    } else {
        // `/var/run` is a link to it, which would lead out of the helper's view.
        "/run/docker.sock"
    }
}

fn security(host: &Host) -> Vec<&'static str> {
    let mut options = vec!["no-new-privileges:true"];
    if host.selinux {
        // As in the start commands under Settings → Host settings: a confined
        // container may not use the socket.
        options.push("label=disable");
    }
    options
}

/// Ghostship's container: what the start commands under Settings → Host settings
/// make, as Portainer takes it.
fn ghostship(host: &Host, look: &Look, image: &str, ours: &str, code: &str, allow: &str) -> Value {
    let mut env = vec![
        format!("GHOSTSHIP_BOTTLESHIP={ours}"),
        format!("GHOSTSHIP_PAIR_CODE={code}"),
        format!("GHOSTSHIP_ALLOW={allow}"),
    ];
    // Its own system's name is the container's id.
    if !host.own_name.is_empty() {
        env.push(format!("GHOSTSHIP_NAME={}", host.own_name));
    }
    let mount = |from: &str, to: &str, options: Option<Value>| {
        let mut mount = json!({
            "Type": "bind",
            "Source": from,
            "Target": format!("/disks/{to}"),
            "ReadOnly": true,
        });
        if let Some(options) = options {
            mount["BindOptions"] = options;
        }
        mount
    };
    let mut mounts = Vec::new();
    for (name, path) in &look.disks {
        if path == "/" {
            for file in &look.system {
                mounts.push(mount(&format!("/{file}"), &format!("{name}/{file}"), None));
            }
        } else if !host.podman {
            mounts.push(mount(path, name, Some(json!({ "NonRecursive": true }))));
        } else {
            // Keep both options.
            let options = json!({ "NonRecursive": true, "Propagation": "private" });
            mounts.push(mount(path, name, Some(options)));
        }
    }
    let mut settings = json!({
        "ReadonlyRootfs": true,
        "CapDrop": ["ALL"],
        "SecurityOpt": security(host),
        // Podman's own restart service only looks for "always".
        "RestartPolicy": { "Name": if host.podman { "always" } else { "unless-stopped" } },
        "Mounts": mounts,
    });
    let mut binds = Vec::new();
    let mut groups = Vec::new();
    for (path, to) in WATCHED {
        // There it can do more than look, as in `host_file`.
        if host.podman && path == BUS {
            continue;
        }
        if let Some((_, group)) = look.there.iter().find(|(there, _)| *there == path) {
            binds.push(format!("{path}:{to}"));
            // The bus lets anyone in. Root's own group (0)
            // opens far more than that one thing: never given.
            if *group != 0 && path != BUS {
                groups.push(group.to_string());
            }
        }
    }
    // Docker confines it, and Ubuntu's bus daemon then refuses it (#683).
    if binds.iter().any(|bind| bind.starts_with(BUS))
        && let Some(options) = settings["SecurityOpt"].as_array_mut()
    {
        options.push(json!("apparmor=unconfined"));
    }
    if look.there.iter().any(|(path, _)| path.contains("suricata")) {
        env.push("GHOSTSHIP_SURICATA_EVE=/suricata/eve.json".to_string());
    }
    let mut container = json!({ "Image": image });
    if host.podman {
        env.push("GHOSTSHIP_SOCKET=/run/podman/podman.sock".to_string());
        container["User"] = json!("0:0");
        binds.push("/run/podman:/run/podman".to_string());
        binds.push(format!("{VOLUME}:/data:U"));
    } else {
        binds.push("/var/run/docker.sock:/var/run/docker.sock".to_string());
        binds.push(format!("{VOLUME}:/data"));
        groups.push(look.socket_group.to_string());
    }
    groups.sort();
    groups.dedup();
    settings["Binds"] = json!(binds);
    settings["GroupAdd"] = json!(groups);
    container["Env"] = json!(env);
    container["HostConfig"] = settings;
    container
}

fn parse_look(said: &str) -> Option<Look> {
    let mut parts = said.split("===");
    let mounts = parts.next()?;
    let socket_group = parts.next()?.trim().parse().ok()?;
    let restarts = parts.next().is_some_and(|rest| rest.contains("on"));
    let there = parts.next().unwrap_or_default().lines();
    let there = there
        .filter_map(|line| {
            let (path, group) = line.trim().split_once(' ')?;
            let (path, _) = WATCHED.iter().find(|(known, _)| *known == path)?;
            Some((*path, group.parse().ok()?))
        })
        .collect();
    let has = parts.next().unwrap_or_default();
    let has: Vec<&str> = has.lines().map(str::trim).collect();
    Some(Look {
        there,
        system: SYSTEM_FILES
            .into_iter()
            .filter(|file| has.contains(file))
            .collect(),
        disks: disks(mounts),
        socket_group,
        restarts,
    })
}

/// File systems that are a disk (not a view of memory, a container or the
/// network).
const DISK_KINDS: [&str; 12] = [
    "ext2", "ext3", "ext4", "xfs", "btrfs", "zfs", "f2fs", "bcachefs", "jfs", "ntfs3", "exfat",
    "fuseblk",
];
/// The system's own corners, never a disk of their own to watch.
const NOT_DISKS: [&str; 9] = [
    "/boot",
    "/dev",
    "/proc",
    "/sys",
    "/run",
    "/snap",
    "/var/lib/docker",
    "/var/lib/containers",
    "/var/snap",
];

/// The disks in a list of mounts, as (name, folder): `/` as "system", then
/// each other disk once, under its folder's last name.
fn disks(mounts: &str) -> Vec<(String, String)> {
    let mut found = vec![("system".to_string(), "/".to_string())];
    let mut rows: Vec<(String, String)> = mounts
        .lines()
        .filter_map(|line| {
            let mut words = line.split(' ');
            let (device, folder, kind) = (words.next()?, words.next()?, words.next()?);
            let folder = unescaped(folder);
            // A single file mounted from elsewhere has a device too; only a
            // folder's name can be told, so Docker's own are left out by place.
            let wanted = DISK_KINDS.contains(&kind)
                && folder.starts_with('/')
                && !folder.chars().any(char::is_control)
                && !NOT_DISKS.iter().any(|place| {
                    folder
                        .strip_prefix(place)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                });
            // One zfs pool is many mounts: they share its space.
            let device = match kind {
                "zfs" => device.split('/').next().unwrap_or(device),
                _ => device,
            };
            wanted.then(|| (device.to_string(), folder))
        })
        .collect();
    let mut seen: HashSet<String> = rows
        .iter()
        .filter(|(_, folder)| folder == "/")
        .map(|(device, _)| device.clone())
        .collect();
    // The outermost folder of a disk stands for it.
    rows.sort_by_key(|(_, folder)| (folder.matches('/').count(), folder.clone()));
    for (device, folder) in rows {
        if folder == "/" || found.len() >= MAX_DISKS || !seen.insert(device) {
            continue;
        }
        let base: String = folder
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                    c
                } else {
                    '-'
                }
            })
            .take(40)
            .collect();
        let base = match base.trim_matches(['.', '-']) {
            "" => "disk".to_string(),
            name => name.to_string(),
        };
        let mut name = base.clone();
        let mut next = 2;
        while found.iter().any(|(taken, _)| *taken == name) {
            name = format!("{base}-{next}");
            next += 1;
        }
        found.push((name, folder));
    }
    found
}

/// `\040` and the like in the kernel's list.
fn unescaped(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = (*first == b'\\')
            .then(|| after.get(..3))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match code {
            Some(byte) => {
                out.push(byte);
                rest = &after[3..];
            }
            None => {
                out.push(*first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
#[path = "portainer_tests.rs"]
mod tests;
