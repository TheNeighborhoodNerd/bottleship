//! Writing Bottleship's file, checking that Traefik took it, and putting the
//! old one back when it didn't.
//!
//! What is under way is noted in the database first, with the old file: if
//! Bottleship stops between writing and checking, the next start finishes it
//! or puts the old file back ([`Traefik::finish`]).

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokio::time::Instant;

use super::api::{Api, ApiError, Believes, First, Readers, Rival, Running};
use super::settings::{self, Facts, Settings};
use super::watch::Watched;
use crate::auth::{AuthError, Event, TraefikSealer, TwoStepAdminSession, record_admin_change};
use crate::caddy::{
    Caddy, KEY_SETTING, KeyBefore, NEW_KEY_GRACE_RELOAD, key_as_before, new_key, read, swap_key,
    write, write_file,
};
use crate::db::Db;

pub const FILE: &str = "bottleship.yml";
/// How long Traefik gets to take a file. It needed 0.1 to 2 seconds.
const TAKES: Duration = Duration::from_secs(15);
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// How long a page waits for it, the first time.
const FIRST: Duration = Duration::from_secs(5);
/// A change another running Bottleship began is left to it this long: twice
/// [`TAKES`], for a file that is put back, and some.
const ANOTHER_ONE: i64 = 60;

pub(crate) const ON: &str = "traefik_on";
pub(super) const API: &str = "traefik_api";
/// The dashboard's name and password, sealed.
const LOGIN: &str = "traefik_login";
const RESOLVER: &str = "traefik_resolver";
/// A connection that was looked at and is not in use yet, sealed.
const DRAFT: &str = "traefik_draft";
/// Before the same change is sent again. A refusal costs one look; a file
/// that was put back changed what Traefik runs, so that waits longer.
const AGAIN: i64 = 60;
const AGAIN_AFTER_PUT_BACK: i64 = 60 * 60;
/// What the names in the file have of this Bottleship ([`settings::prefix`]).
const ID: &str = "traefik_id";
pub(super) const UNFINISHED: &str = "traefik_unfinished";

/// Bottleship's hold on Traefik. The names, apps and key are Caddy's: there is
/// one of each, whichever proxy is in front.
#[derive(Clone)]
pub struct Traefik {
    pub(super) db: Db,
    pub(super) caddy: Caddy,
    /// The folder Traefik's file provider watches (`BOTTLESHIP_TRAEFIK_DIR`),
    /// as Bottleship sees it. Never typed on a page.
    folder: Option<Arc<PathBuf>>,
    sealer: TraefikSealer,
    /// One change at a time.
    pub(super) one: Arc<Mutex<()>>,
    pub(super) watched: Arc<std::sync::Mutex<Option<Watched>>>,
    tried: Arc<std::sync::Mutex<Option<Tried>>>,
    /// This running Bottleship, in what it has under way.
    me: Arc<str>,
}

/// The last time Traefik was given what Bottleship has.
#[derive(Clone)]
struct Tried {
    at: i64,
    facts: Facts,
    /// `None`: under way.
    outcome: Option<Outcome>,
}

impl Tried {
    /// Whether to send, now that this is what Bottleship has.
    fn due(&self, facts: &Facts, now: i64) -> bool {
        let wait = match &self.outcome {
            _ if self.facts != *facts => return true,
            Some(Outcome::Taken(_)) => return false,
            Some(Outcome::PutBack { .. } | Outcome::StillThere(_)) => AGAIN_AFTER_PUT_BACK,
            Some(_) | None => AGAIN,
        };
        now - self.at >= wait
    }
}

/// What a connection leads to, before anything is changed.
#[derive(Debug, Clone)]
pub struct Look {
    pub version: String,
    /// Each address, and the app's name when it is an app behind the sign-in.
    pub names: Vec<(String, Option<String>)>,
    /// The owner's certificate resolvers, to choose from.
    pub resolvers: Vec<String>,
    pub usual_resolver: Option<String>,
    /// What runs on an entry point before Bottleship's sign-in.
    pub first: Vec<First>,
    /// Its API answers without a password.
    pub open: bool,
    /// Why Bottleship's file can't go there; both lists are whole.
    pub refused: Option<Outcome>,
    pub believes: Vec<Believes>,
    pub rivals: Vec<Rival>,
}

/// How the owner's Traefik is reached.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Reach {
    pub api: String,
    pub name: String,
    pub password: String,
    pub resolver: Option<String>,
}

/// A change begun and not yet known to be good.
#[derive(Debug, Serialize, Deserialize)]
struct Unfinished {
    /// What was there before; `None`: no file.
    old: Option<String>,
    /// The keys before it, when the change is a new key.
    #[serde(default)]
    keys: Option<KeyBefore>,
    /// Which running Bottleship began it, and when: the setup command changes
    /// Traefik beside the Bottleship that visitors use.
    #[serde(default)]
    by: String,
    #[serde(default)]
    since: i64,
}

impl Unfinished {
    /// Someone else is still at it. Nobody takes this long.
    fn under_way(&self, me: &str, now: i64) -> bool {
        self.by != me && (0..ANOTHER_ONE).contains(&(now - self.since))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Traefik runs it. Who can read the key in Traefik's API is for the
    /// owner to know.
    Taken(Readers),
    /// `BOTTLESHIP_TRAEFIK_DIR` isn't set.
    NoFolder,
    NoDomain,
    /// No address for Traefik's API that can be asked.
    NoApiAddress,
    Api(ApiError),
    /// Traefik has no entry point for web visitors.
    NoEntry,
    /// A visitor could make up their address there. Only the owner can
    /// change it: these are start settings.
    Believes(Vec<Believes>),
    /// Someone else's routers could answer for Bottleship's names.
    Rivals(Vec<Rival>),
    /// This router shows Traefik's API, and with it Bottleship's key, to
    /// whoever asks.
    KeyShown(String),
    /// This app points at something Bottleship protects.
    UpstreamProtected(String),
    /// The text didn't read back as meant; nothing was written.
    BadText,
    CouldNotWrite(String),
    /// There is a file with that name that Bottleship didn't write, such as
    /// the settings pasted from the Proxy page: it stays as it is.
    FileNotOurs,
    /// Traefik didn't take it, and the old file is back. `confirmed`: Traefik
    /// was seen running the old one again.
    PutBack {
        why: Vec<String>,
        confirmed: bool,
    },
    /// Traefik didn't take it, and the old file couldn't be put back either.
    StillThere(String),
}

/// What became of taking the file away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    /// `confirmed`: Traefik was seen running without it.
    Removed {
        confirmed: bool,
    },
    /// `BOTTLESHIP_TRAEFIK_DIR` isn't set, and Traefik may still run the file.
    NoFolder,
    CouldNotRead(String),
    CouldNotWrite(String),
}

/// What there is to write, and where to ask.
pub(super) struct Plan {
    pub(super) facts: Facts,
    pub(super) api: Option<Api>,
}

impl Traefik {
    pub fn new(db: Db, caddy: Caddy, folder: Option<PathBuf>, sealer: TraefikSealer) -> Self {
        Self {
            db,
            caddy,
            folder: folder.map(Arc::new),
            sealer,
            one: Arc::new(Mutex::new(())),
            watched: Arc::default(),
            tried: Arc::default(),
            me: crate::auth::random_bytes::<8>()
                .map(|bytes| crate::auth::hex(&bytes))
                .unwrap_or_default()
                .into(),
        }
    }

    /// One that is off, for a test's state.
    pub fn for_tests(db: Db, auth: &crate::auth::Auth) -> Self {
        let caddy = Caddy::new(db.clone(), crate::caddy::CaddyPaths::default());
        Self::new(db, caddy, None, auth.traefik_sealer())
    }

    pub fn has_folder(&self) -> bool {
        self.folder.is_some()
    }

    /// What became of the last change, when Traefik doesn't have it.
    pub fn behind(&self) -> Option<Option<Outcome>> {
        let tried = self.tried.lock().ok()?.clone()?;
        match tried.outcome {
            Some(Outcome::Taken(_)) => None,
            other => Some(other),
        }
    }

    fn note(&self, tried: Option<Tried>) {
        if let Ok(mut kept) = self.tried.lock() {
            *kept = tried;
        }
    }

    async fn facts(&self) -> Result<Option<Facts>, AuthError> {
        let connection = self.connection().await?;
        Ok(self.plan(&connection).await?.map(|plan| plan.facts))
    }

    /// Keeps what became of these facts: the ones the file was made from. What
    /// was changed while Traefik took it is not in the file.
    fn note_sent(&self, now: i64, sent: Option<Facts>, outcome: &Outcome) {
        self.note(sent.map(|facts| Tried {
            at: now,
            facts,
            outcome: Some(outcome.clone()),
        }));
    }

    /// Whether Traefik took everything as Bottleship has it now. Not known
    /// right after a start, so not yet either.
    pub async fn has_all(&self) -> Result<bool, AuthError> {
        let tried = self.tried.lock().ok().and_then(|tried| tried.clone());
        let Some(Tried {
            facts,
            outcome: Some(Outcome::Taken(_)),
            ..
        }) = tried
        else {
            return Ok(false);
        };
        Ok(self.facts().await? == Some(facts))
    }

    /// Sends it all again, and says at which address of Bottleship's Traefik
    /// has it now; `None` when it didn't take it. Asked before going online,
    /// when Bottleship answers only through Traefik: what it took once, or
    /// for another address, would shut everyone out.
    pub async fn answers_at(&self, now: i64) -> Result<Option<String>, AuthError> {
        Ok(match self.send(now).await? {
            Some((Outcome::Taken(_), Some(facts))) => Some(facts.domain),
            _ => None,
        })
    }

    /// Right after a start, or after the setup command connected Traefik,
    /// nothing is known yet: a page that needs to know doesn't wait for the
    /// next minute.
    pub async fn catch_up_first(&self, now: i64) -> Result<(), AuthError> {
        if self.tried.lock().is_ok_and(|tried| tried.is_some()) {
            return Ok(());
        }
        match tokio::time::timeout(FIRST, self.catch_up(now)).await {
            Ok(done) => done,
            // It goes on by itself.
            Err(_) => Ok(()),
        }
    }

    /// Sends Traefik what changed since the last time, if anything did. Run
    /// after everything an admin does and once a minute, so that no way of
    /// changing an address can be forgotten here.
    pub async fn catch_up(&self, now: i64) -> Result<(), AuthError> {
        if !self.is_on().await? {
            return Ok(());
        }
        let Some(facts) = self.facts().await? else {
            return Ok(());
        };
        {
            let Ok(mut tried) = self.tried.lock() else {
                return Ok(());
            };
            if tried.as_ref().is_some_and(|tried| !tried.due(&facts, now)) {
                return Ok(());
            }
            *tried = Some(Tried {
                at: now,
                facts,
                outcome: None,
            });
        }
        self.send_again(now).await
    }

    /// Sends it all again, whatever became of it last time.
    pub async fn send_again(&self, now: i64) -> Result<(), AuthError> {
        self.send(now).await.map(|_| ())
    }

    /// Looks through a connection without changing anything, and keeps it for
    /// [`Self::draft`]. `Err`: it got no further than that.
    pub async fn try_out(&self, reach: &Reach) -> Result<Result<Look, Outcome>, AuthError> {
        let sealed = serde_json::to_vec(reach).map_err(|_| AuthError::Random)?;
        let sealed = BASE64.encode(self.sealer.seal(&sealed).map_err(|_| AuthError::Random)?);
        self.save(move |db| write(db, DRAFT, &sealed)).await?;
        let Some(folder) = self.folder.clone() else {
            return Ok(Err(Outcome::NoFolder));
        };
        let Some(Plan { facts, api }) = self.plan(reach).await? else {
            return Ok(Err(Outcome::NoDomain));
        };
        let Some(api) = api else {
            return Ok(Err(Outcome::NoApiAddress));
        };
        let running = match api.running().await {
            Err(error) => return Ok(Err(Outcome::Api(error))),
            Ok(running) => running,
        };
        let prefix = facts.prefix();
        let mut refused = ready(&running, &facts).err();
        match there(&folder).await {
            Err(error) => refused = Some(Outcome::CouldNotWrite(error)),
            Ok(Some(text)) if !settings::is_ours(&text, &prefix) => {
                refused = Some(Outcome::FileNotOurs);
            }
            Ok(_) => {}
        }
        let plain = std::iter::once(&facts.domain).chain(&facts.websites);
        let apps = facts.apps.iter();
        Ok(Ok(Look {
            version: running.version.clone(),
            names: plain
                .map(|name| (name.clone(), None))
                .chain(apps.map(|app| (app.address.clone(), Some(app.comment_name.clone()))))
                .collect(),
            resolvers: running.resolvers(),
            usual_resolver: running.usual_resolver(),
            first: running.first(),
            open: running.readers() == Readers::Port,
            refused,
            believes: running.believes(),
            rivals: running.rivals(&prefix, &facts.names()),
        }))
    }

    /// The connection last looked through, else the one in use.
    pub async fn draft(&self) -> Result<Reach, AuthError> {
        let draft = self
            .read(|db| read(db, DRAFT))
            .await?
            .and_then(|sealed| BASE64.decode(sealed).ok())
            .and_then(|sealed| self.sealer.open(&sealed))
            .and_then(|text| serde_json::from_slice(&text).ok());
        match draft {
            Some(draft) => Ok(draft),
            None => self.connection().await,
        }
    }

    pub async fn is_on(&self) -> Result<bool, AuthError> {
        self.read(|db| Ok(read(db, ON)?.is_some())).await
    }

    pub(super) async fn read<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db.read(work).await.map_err(AuthError::Db)
    }

    pub(super) async fn save<F>(&self, work: F) -> Result<(), AuthError>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<()> + Send + 'static,
    {
        self.db
            .call(move |db| {
                let db = db.transaction()?;
                work(&db)?;
                db.commit()
            })
            .await
            .map_err(AuthError::Db)
    }

    /// The connection that is in use.
    pub(super) async fn connection(&self) -> Result<Reach, AuthError> {
        let (api, login, resolver) = self
            .read(|db| Ok((read(db, API)?, read(db, LOGIN)?, read(db, RESOLVER)?)))
            .await?;
        let (name, password) = login
            .and_then(|sealed| BASE64.decode(sealed).ok())
            .and_then(|sealed| self.sealer.open(&sealed))
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        Ok(Reach {
            api: api.unwrap_or_default(),
            name,
            password,
            resolver,
        })
    }

    /// Made once, then the same for good.
    async fn prefix(&self) -> Result<String, AuthError> {
        if let Some(id) = self.read(|db| read(db, ID)).await? {
            return Ok(settings::prefix(&id));
        }
        let new = crate::auth::random_bytes::<4>().map_err(|_| AuthError::Random)?;
        let new = crate::auth::hex(&new);
        self.save(move |db| match read(db, ID)? {
            Some(_) => Ok(()),
            None => write(db, ID, &new),
        })
        .await?;
        let id = self.read(|db| read(db, ID)).await?;
        id.map(|id| settings::prefix(&id)).ok_or(AuthError::Random)
    }

    pub(super) async fn plan(&self, connection: &Reach) -> Result<Option<Plan>, AuthError> {
        let Some(key) = self.caddy.proxy_key().await? else {
            return Err(AuthError::Random);
        };
        self.prefix().await?;
        let upstream = self.caddy.paths().upstream.clone();
        let resolver = connection.resolver.clone();
        let facts = self
            .read(move |db| {
                let id = read(db, ID)?.unwrap_or_default();
                Ok(crate::caddy::proxy_names(db)?.map(|names| Facts {
                    domain: names.domain,
                    websites: names.websites,
                    apps: names.apps,
                    upstream,
                    key,
                    id,
                    resolver,
                }))
            })
            .await?;
        Ok(facts.map(|facts| Plan {
            facts,
            api: Api::new(&connection.api, &connection.name, &connection.password),
        }))
    }

    /// What Traefik says about itself now, and what Bottleship wants there.
    pub(super) async fn look(
        &self,
    ) -> Result<Option<(Facts, Result<Running, ApiError>)>, AuthError> {
        let connection = self.connection().await?;
        let Some(Plan {
            facts,
            api: Some(api),
        }) = self.plan(&connection).await?
        else {
            return Ok(None);
        };
        Ok(Some((facts, api.running().await)))
    }

    /// Writes the file through this connection and, once Traefik runs it,
    /// keeps the connection and says that Traefik is Bottleship's proxy.
    pub async fn put(
        &self,
        who: &TwoStepAdminSession,
        connection: Reach,
        from: IpAddr,
        now: i64,
    ) -> Result<Outcome, AuthError> {
        let who = who.as_admin();
        self.put_with(connection, now, move |db| {
            record_admin_change(db, now, &who, Event::SettingChanged, ON, None, from)
        })
        .await
    }

    pub(super) async fn put_with<F>(
        &self,
        connection: Reach,
        now: i64,
        record: F,
    ) -> Result<Outcome, AuthError>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<()> + Send + 'static,
    {
        let me = self.clone();
        to_the_end(async move {
            let _one = me.one.lock().await;
            let (outcome, sent) = me.write_and_check(&connection, None).await?;
            if !matches!(outcome, Outcome::Taken(_)) {
                return Ok(outcome);
            }
            let login = if connection.name.is_empty() {
                String::new()
            } else {
                let text = serde_json::to_vec(&(&connection.name, &connection.password))
                    .map_err(|_| AuthError::Random)?;
                BASE64.encode(me.sealer.seal(&text).map_err(|_| AuthError::Random)?)
            };
            me.save(move |db| {
                write(db, ON, "1")?;
                write(db, API, &connection.api)?;
                write(db, LOGIN, &login)?;
                let resolver = connection.resolver.as_deref().unwrap_or_default();
                write(db, RESOLVER, resolver)?;
                write(db, DRAFT, "")?;
                record(db)
            })
            .await?;
            me.note_sent(now, sent, &outcome);
            Ok(outcome)
        })
        .await
    }

    /// Writes it again with the connection in use, such as after an app was
    /// added. `None` while Traefik isn't Bottleship's proxy.
    async fn send(&self, now: i64) -> Result<Option<(Outcome, Option<Facts>)>, AuthError> {
        let me = self.clone();
        // To the end here too: the outcome is kept for the next page.
        to_the_end(async move {
            let _one = me.one.lock().await;
            if !me.is_on().await? {
                me.note(None);
                return Ok(None);
            }
            let connection = me.connection().await?;
            let (outcome, sent) = me.write_and_check(&connection, None).await?;
            me.note_sent(now, sent.clone(), &outcome);
            Ok(Some((outcome, sent)))
        })
        .await
    }

    /// A new key for Bottleship and Traefik together. The old one still counts
    /// for two minutes, and comes back if Traefik doesn't take the file.
    pub async fn make_new_key(
        &self,
        who: &TwoStepAdminSession,
        from: IpAddr,
        now: i64,
    ) -> Result<Option<Outcome>, AuthError> {
        let who = who.as_admin();
        self.change_key(now, move |db| {
            record_admin_change(
                db,
                now,
                &who,
                Event::SettingChanged,
                KEY_SETTING,
                None,
                from,
            )
        })
        .await
    }

    pub(super) async fn change_key<F>(
        &self,
        now: i64,
        record: F,
    ) -> Result<Option<Outcome>, AuthError>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<()> + Send + 'static,
    {
        let me = self.clone();
        to_the_end(async move {
            let _one = me.one.lock().await;
            if !me.is_on().await? {
                return Ok(None);
            }
            let connection = me.connection().await?;
            let new = (new_key().ok_or(AuthError::Random)?, now);
            let (outcome, sent) = me.write_and_check(&connection, Some(new)).await?;
            if matches!(outcome, Outcome::Taken(_)) {
                me.save(record).await?;
                me.note_sent(now, sent, &outcome);
            }
            Ok(Some(outcome))
        })
        .await
    }

    /// `new`: a key to change to, and the time. With the outcome, what the
    /// file was made from, or would have been.
    async fn write_and_check(
        &self,
        connection: &Reach,
        new: Option<(String, i64)>,
    ) -> Result<(Outcome, Option<Facts>), AuthError> {
        let Some(Plan { mut facts, api }) = self.plan(connection).await? else {
            return Ok((Outcome::NoDomain, None));
        };
        let outcome = self.write_these(&mut facts, api, new).await?;
        Ok((outcome, Some(facts)))
    }

    async fn write_these(
        &self,
        facts: &mut Facts,
        api: Option<Api>,
        new: Option<(String, i64)>,
    ) -> Result<Outcome, AuthError> {
        let Some(folder) = self.folder.clone() else {
            return Ok(Outcome::NoFolder);
        };
        let Some(api) = api else {
            return Ok(Outcome::NoApiAddress);
        };
        for app in &facts.apps {
            if crate::fetch::upstream_reaches_protected(&app.upstream).await {
                return Ok(Outcome::UpstreamProtected(app.comment_name.clone()));
            }
        }
        // One left from before is settled first: its old file is the good one.
        if let Err(error) = self.settle(&folder, Some(&api)).await? {
            return Ok(Outcome::CouldNotWrite(error));
        }
        if let Some((key, _)) = &new {
            facts.key.clone_from(key);
        }
        let old = match there(&folder).await {
            Ok(old) => old,
            Err(error) => return Ok(Outcome::CouldNotWrite(error)),
        };
        let prefix = facts.prefix();
        if old
            .as_deref()
            .is_some_and(|old| !settings::is_ours(old, &prefix))
        {
            return Ok(Outcome::FileNotOurs);
        }
        let running = match api.running().await {
            Err(error) => return Ok(Outcome::Api(error)),
            Ok(running) => running,
        };
        let settings = match ready(&running, facts) {
            Err(refused) => return Ok(refused),
            Ok(settings) => settings,
        };

        self.begin(old.clone(), new).await?;
        if let Err(error) = put_file(&folder, Some(&settings.text)).await {
            // The rename is the last step: the old file is still there.
            self.undone().await?;
            return Ok(Outcome::CouldNotWrite(error));
        }
        let why = match wait_until(&api, |running| running.took(&settings, &facts.key)).await {
            Ok(running) => {
                self.save(|db| write(db, UNFINISHED, "")).await?;
                return Ok(Outcome::Taken(running.readers()));
            }
            Err(why) => why,
        };
        if let Err(error) = put_file(&folder, old.as_deref()).await {
            // The note stays: it is tried again every minute.
            return Ok(Outcome::StillThere(error));
        }
        self.undone().await?;
        let confirmed = wait_until(&api, |running| back(running, old.as_deref(), &prefix))
            .await
            .is_ok();
        Ok(Outcome::PutBack { why, confirmed })
    }

    /// Settles a change that was under way when Bottleship stopped. Run at the
    /// start and with every look.
    pub async fn finish(&self) -> Result<(), AuthError> {
        let _one = self.one.lock().await;
        let Some(folder) = self.folder.clone() else {
            return Ok(());
        };
        let connection = self.connection().await?;
        let api = Api::new(&connection.api, &connection.name, &connection.password);
        if let Err(error) = self.settle(&folder, api.as_ref()).await? {
            eprintln!("Bottleship could not settle Traefik's settings file: {error}");
        }
        Ok(())
    }

    /// The new file stays only if Traefik is seen running it just as it was
    /// meant; anything else, no answer included, puts the old one back. The
    /// inner error: not settled, and the note stays.
    async fn settle(
        &self,
        folder: &Path,
        api: Option<&Api>,
    ) -> Result<Result<(), String>, AuthError> {
        let Some(note) = self.read(|db| read(db, UNFINISHED)).await? else {
            return Ok(Ok(()));
        };
        let Ok(note) = serde_json::from_str::<Unfinished>(&note) else {
            return Ok(Err("the note of the last change can't be read".to_string()));
        };
        if note.under_way(&self.me, crate::web::now()) {
            return Ok(Err("another change is under way".to_string()));
        }
        let old = note.old;
        let there = match there(folder).await {
            Ok(there) => there,
            Err(error) => return Ok(Err(error)),
        };
        if there == old {
            self.undone().await?;
            return Ok(Ok(()));
        }
        let prefix = self.prefix().await?;
        let good = match (api, there.as_deref().and_then(settings::mark_in)) {
            (Some(api), Some(mark)) => api
                .running()
                .await
                .is_ok_and(|running| running.has_mark(&mark) && running.ours_all_work(&prefix)),
            _ => false,
        };
        if good {
            self.save(|db| write(db, UNFINISHED, "")).await?;
            return Ok(Ok(()));
        }
        if let Err(error) = put_file(folder, old.as_deref()).await {
            return Ok(Err(error));
        }
        self.undone().await?;
        Ok(Ok(()))
    }

    /// Notes what is about to change; a new key counts from the same moment.
    /// Until a change that another running Bottleship began is over.
    pub async fn wait_for_the_other(&self) -> Result<(), AuthError> {
        let mut waited = false;
        loop {
            let note = self.read(|db| read(db, UNFINISHED)).await?;
            let note = note.and_then(|text| serde_json::from_str::<Unfinished>(&text).ok());
            let busy = note.is_some_and(|note| note.under_way(&self.me, crate::web::now()));
            if !busy {
                break;
            }
            waited = true;
            tokio::time::sleep(LOOK_EVERY).await;
        }
        if waited {
            // It saves that it is in use right after.
            tokio::time::sleep(LOOK_EVERY * 4).await;
        }
        Ok(())
    }

    /// In use, or a file of Bottleship's or a note of a change is left.
    pub async fn has_something_there(&self) -> Result<bool, AuthError> {
        if self.is_on().await? || self.read(|db| read(db, UNFINISHED)).await?.is_some() {
            return Ok(true);
        }
        let Some(folder) = self.folder.as_deref() else {
            return Ok(false);
        };
        let prefix = self.prefix().await?;
        let text = there(folder).await.ok().flatten();
        Ok(text.is_some_and(|text| settings::is_ours(&text, &prefix)))
    }

    async fn begin(
        &self,
        old: Option<String>,
        new: Option<(String, i64)>,
    ) -> Result<(), AuthError> {
        let me = Arc::clone(&self.me);
        self.save(move |db| {
            let keys = match new {
                Some((key, now)) => Some(swap_key(db, &key, now + NEW_KEY_GRACE_RELOAD)?),
                None => None,
            };
            let unfinished = Unfinished {
                old,
                keys,
                by: me.to_string(),
                since: crate::web::now(),
            };
            let note = serde_json::to_string(&unfinished)
                .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
            write(db, UNFINISHED, &note)
        })
        .await
    }

    /// The old file is there again: so is its key.
    async fn undone(&self) -> Result<(), AuthError> {
        self.save(|db| {
            let note = read(db, UNFINISHED)?
                .and_then(|text| serde_json::from_str::<Unfinished>(&text).ok());
            if let Some(keys) = note.and_then(|note| note.keys) {
                key_as_before(db, &keys)?;
            }
            write(db, UNFINISHED, "")
        })
        .await
    }

    /// What Bottleship's names would be answered by without its file: shown
    /// and agreed to before [`Self::take_away`].
    pub async fn open_without(&self) -> Result<Option<Vec<Rival>>, AuthError> {
        let Some((facts, Ok(running))) = self.look().await? else {
            return Ok(None);
        };
        let apps: Vec<String> = facts.apps.iter().map(|app| app.address.clone()).collect();
        Ok(Some(running.without_ours(&facts.prefix(), &apps)))
    }

    /// Removes Bottleship's file: Traefik is no longer its proxy. The
    /// connection is kept for another time.
    pub async fn take_away(
        &self,
        who: &TwoStepAdminSession,
        from: IpAddr,
        now: i64,
    ) -> Result<Removal, AuthError> {
        let who = who.as_admin();
        self.remove(move |db| {
            record_admin_change(db, now, &who, Event::SettingChanged, ON, None, from)
        })
        .await
    }

    pub(super) async fn remove<F>(&self, record: F) -> Result<Removal, AuthError>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<()> + Send + 'static,
    {
        let me = self.clone();
        to_the_end(async move {
            let _one = me.one.lock().await;
            let prefix = me.prefix().await?;
            match me.folder.as_deref() {
                Some(folder) => match there(folder).await {
                    Err(error) => return Ok(Removal::CouldNotRead(error)),
                    // One that this Bottleship didn't write stays.
                    Ok(Some(text)) if settings::is_ours(&text, &prefix) => {
                        if let Err(error) = put_file(folder, None).await {
                            return Ok(Removal::CouldNotWrite(error));
                        }
                    }
                    Ok(_) => {}
                },
                // Only when Traefik itself says that it is gone.
                None => match me.look().await? {
                    Some((_, Ok(running))) if !running.has_ours(&prefix) => {}
                    _ => return Ok(Removal::NoFolder),
                },
            }
            me.save(move |db| {
                write(db, UNFINISHED, "")?;
                write(db, ON, "")?;
                record(db)
            })
            .await?;
            me.note(None);
            if let Ok(mut watched) = me.watched.lock() {
                *watched = None;
            }
            let connection = me.connection().await?;
            let confirmed = match Api::new(&connection.api, &connection.name, &connection.password)
            {
                Some(api) => wait_until(&api, |running| back(running, None, &prefix))
                    .await
                    .is_ok(),
                None => false,
            };
            Ok(Removal::Removed { confirmed })
        })
        .await
    }
}

/// Runs it whether or not whoever asked is still there: a browser that goes
/// away must not leave a file unchecked.
async fn to_the_end<T: Send + 'static>(
    work: impl Future<Output = Result<T, AuthError>> + Send + 'static,
) -> Result<T, AuthError> {
    tokio::spawn(work)
        .await
        .map_err(|_| AuthError::Interrupted)?
}

/// The file as it is; `None` only when there is none.
async fn there(folder: &Path) -> Result<Option<String>, String> {
    let path = folder.join(FILE);
    match tokio::fs::read_to_string(&path).await {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// Everything that must be right before anything is written.
pub(super) fn ready(running: &Running, facts: &Facts) -> Result<Settings, Outcome> {
    let entries = running.entries();
    if entries.all.is_empty() {
        return Err(Outcome::NoEntry);
    }
    let believes = running.believes();
    if !believes.is_empty() {
        return Err(Outcome::Believes(believes));
    }
    let rivals = running.rivals(&facts.prefix(), &facts.names());
    if !rivals.is_empty() {
        return Err(Outcome::Rivals(rivals));
    }
    if let Readers::Router(name) = running.readers() {
        return Err(Outcome::KeyShown(name));
    }
    settings::build(facts, &entries).ok_or(Outcome::BadText)
}

/// Whether Traefik is back to the old file (or to none).
fn back(running: &Running, old: Option<&str>, prefix: &str) -> Result<(), Vec<String>> {
    let is_back = match old {
        None => !running.has_ours(prefix),
        // Without a mark it isn't one of ours, and there is nothing to see.
        Some(old) => settings::mark_in(old).is_none_or(|mark| running.has_mark(&mark)),
    };
    if is_back { Ok(()) } else { Err(Vec::new()) }
}

/// Asks until it is so, or [`TAKES`] is over: then what was wrong last.
async fn wait_until(
    api: &Api,
    so: impl Fn(&Running) -> Result<(), Vec<String>>,
) -> Result<Running, Vec<String>> {
    let end = Instant::now() + TAKES;
    loop {
        let wrong = match api.running().await {
            Ok(running) => match so(&running) {
                Ok(()) => return Ok(running),
                Err(wrong) => wrong,
            },
            Err(error) => vec![super::words::api(&error)],
        };
        if Instant::now() >= end {
            return Err(wrong);
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// Puts the file there in one step, or takes it away.
async fn put_file(folder: &Path, text: Option<&str>) -> Result<(), String> {
    let path = folder.join(FILE);
    match text {
        Some(text) => write_file(folder, &path, text).await?,
        None => match tokio::fs::remove_file(&path).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("{}: {error}", path.display()));
            }
            _ => {}
        },
    }
    // So a power cut can't bring the other one back.
    let folder = folder.to_path_buf();
    let kept = tokio::task::spawn_blocking(move || std::fs::File::open(folder)?.sync_all()).await;
    if !matches!(kept, Ok(Ok(()))) {
        eprintln!("Bottleship could not make sure Traefik's settings folder is saved to disk.");
    }
    Ok(())
}

#[cfg(test)]
#[path = "apply_tests.rs"]
mod tests;
