//! Connecting Traefik and letting go of it with a command on the server, for
//! the setup script. Asks for no proof, because anyone who can run commands
//! there already controls Bottleship. It goes online only from the page.

use super::api::First;
use super::apply::{ON, Outcome, Plan, Reach, Removal, Traefik};
use crate::auth::{AuthError, Event, record_system_change};
use crate::caddy::DomainRefused;

/// What came of it, and the certificate resolver that was chosen.
#[derive(Debug)]
pub struct Connected {
    pub outcome: Outcome,
    pub resolver: Option<String>,
    /// What runs on an entry point before Bottleship's sign-in.
    pub first: Vec<First>,
}

impl Traefik {
    /// `bottleship traefik-connect`: the domain, then the same checks and the
    /// same file as "Use Traefik" on the Proxy page.
    pub async fn connect_from_server_shell(
        &self,
        typed: &str,
        mut reach: Reach,
        now: i64,
    ) -> Result<Result<Connected, DomainRefused>, AuthError> {
        let saved = self.caddy.set_domain_from_server_shell(typed, now).await?;
        if let Err(refused) = saved {
            return Ok(Err(refused));
        }
        // Nobody is there to choose one, and without it Traefik would answer
        // with a certificate no browser trusts.
        let mut first = Vec::new();
        if let Some(Plan { api: Some(api), .. }) = self.plan(&reach).await?
            && let Ok(running) = api.running().await
        {
            first = running.first();
            if reach.resolver.is_none() {
                reach.resolver = running.usual_resolver();
            }
        }
        let resolver = reach.resolver.clone();
        let outcome = self
            .put_with(reach, now, move |db| {
                record_system_change(db, now, Event::SettingChanged, ON, ("", "1"), None)
            })
            .await?;
        Ok(Ok(Connected {
            outcome,
            resolver,
            first,
        }))
    }

    /// `bottleship traefik-disconnect`: as "Stop using Traefik". Which apps
    /// become open is for the caller to ask about first ([`Traefik::without`]).
    pub async fn take_away_from_server_shell(&self, now: i64) -> Result<Removal, AuthError> {
        self.remove(move |db| {
            record_system_change(db, now, Event::SettingChanged, ON, ("1", ""), None)
        })
        .await
    }
}
