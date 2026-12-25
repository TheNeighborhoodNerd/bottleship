//! Looks at Traefik once a minute. A router the owner adds later can open an
//! app that Bottleship guards, and nothing else would notice before the daily
//! self-tests.

use std::time::Duration;

use super::api::{ApiError, Believes, Rival};
use super::{Traefik, apply};
use crate::auth::AuthError;
use crate::caddy::self_test::{Check, Line, Verdict};
use crate::caddy::{read, write};
use crate::events::{self, EventKind};

const EVERY: Duration = Duration::from_secs(60);
/// The openings already told of.
const TOLD: &str = "traefik_open";

/// The last look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watched {
    pub at: i64,
    pub seen: Result<State, ApiError>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub version: String,
    /// Routers that could answer for Bottleship's names without its sign-in.
    pub rivals: Vec<Rival>,
    pub believes: Vec<Believes>,
    /// What isn't as in Bottleship's file; empty when Traefik runs it.
    pub not_taken: Vec<String>,
}

impl Traefik {
    pub fn watched(&self) -> Option<Watched> {
        self.watched.lock().ok()?.clone()
    }

    /// Looks now. `None` while Traefik isn't Bottleship's proxy.
    pub async fn watch(&self, now: i64) -> Result<Option<Watched>, AuthError> {
        if !self.is_on().await? {
            return Ok(None);
        }
        // A change under way says more itself.
        let Ok(_one) = self.one.try_lock() else {
            return Ok(self.watched());
        };
        let Some((facts, running)) = self.look().await? else {
            return Ok(None);
        };
        let seen = running.map(|running| {
            let not_taken = super::settings::build(&facts, &running.entries())
                .map(|settings| {
                    running
                        .took(&settings, &facts.key)
                        .err()
                        .unwrap_or_default()
                })
                .unwrap_or_else(|| vec![apply::FILE.to_string()]);
            let prefix = facts.prefix();
            let mut rivals = running.rivals(&prefix, &facts.names());
            rivals.extend(running.ungated(&prefix));
            State {
                version: running.version.clone(),
                rivals,
                believes: running.believes(),
                not_taken,
            }
        });
        // No answer says nothing about what is open: what was told stays.
        if let Ok(state) = &seen {
            let rivals = state.rivals.clone();
            self.save(move |db| tell(db, &rivals, now)).await?;
        }
        let watched = Watched { at: now, seen };
        if let Ok(mut kept) = self.watched.lock() {
            *kept = Some(watched.clone());
        }
        Ok(Some(watched))
    }

    /// The self-tests' lines about Traefik itself, in place of Caddy's setup.
    pub async fn setup_lines(&self, now: i64) -> Result<Vec<Line>, AuthError> {
        let line = |subject: &str, verdict, detail: String| Line {
            check: Check::TraefikSetup,
            subject: subject.to_string(),
            verdict,
            detail,
        };
        let state = match self.watch(now).await?.map(|watched| watched.seen) {
            None => return Ok(Vec::new()),
            Some(Err(error)) => {
                return Ok(vec![line(
                    "",
                    Verdict::TraefikUnreachable,
                    super::words::api(&error),
                )]);
            }
            Some(Ok(state)) => state,
        };
        let mut lines = Vec::new();
        for rival in &state.rivals {
            lines.push(line(
                &rival.name,
                Verdict::OtherRouter,
                rival.router.clone(),
            ));
        }
        for believes in &state.believes {
            lines.push(line(
                &believes.entry,
                Verdict::BelievesVisitors,
                believes.setting.clone(),
            ));
        }
        if !state.not_taken.is_empty() {
            lines.push(line("", Verdict::SetupChanged, state.not_taken.join(", ")));
        }
        if lines.is_empty() {
            lines.push(line("", Verdict::Passed, String::new()));
        }
        Ok(lines)
    }
}

/// One alert for each new opening, at any hour; one that went away and comes
/// back is new again.
fn tell(db: &rusqlite::Connection, rivals: &[Rival], now: i64) -> rusqlite::Result<()> {
    let told: Vec<Rival> = read(db, TOLD)?
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    if told == rivals {
        return Ok(());
    }
    for rival in rivals.iter().filter(|rival| !told.contains(rival)) {
        let subject: String = [&rival.name, " (", &rival.router, ")"]
            .concat()
            .chars()
            .take(200)
            .collect();
        events::record_urgent(db, EventKind::AppOpened, &subject, now)?;
    }
    write(db, TOLD, &serde_json::to_string(rivals).unwrap_or_default())
}

/// Settles what was left, then looks for as long as Bottleship runs.
pub async fn keep_watching(traefik: Traefik) {
    loop {
        // Again each time: a folder that can't be read now may be later.
        if let Err(error) = traefik.finish().await {
            eprintln!("Bottleship could not finish its last change to Traefik: {error}");
        }
        if let Err(error) = traefik.catch_up(crate::web::now()).await {
            eprintln!("Bottleship could not send Traefik what changed: {error}");
        }
        if let Err(error) = traefik.watch(crate::web::now()).await {
            eprintln!("Bottleship could not look at Traefik: {error}");
        }
        tokio::time::sleep(EVERY).await;
    }
}
