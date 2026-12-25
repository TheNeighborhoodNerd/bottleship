//! What happens to each address when Bottleship's file leaves Traefik.

use super::api::Rival;
use super::apply::Traefik;
use crate::auth::AuthError;

/// What stopping would open and shut.
pub struct Without {
    pub domain: String,
    /// Other sites of Bottleship's: they only stop.
    pub sites: Vec<String>,
    /// Address and name of each app behind the sign-in.
    pub apps: Vec<(String, String)>,
    /// `None`: Traefik doesn't answer.
    pub rivals: Option<Vec<Rival>>,
}

impl Without {
    /// The routers that could let people in to this app.
    pub fn opened_by(&self, address: &str) -> Vec<&Rival> {
        let all = self.rivals.iter().flatten();
        all.filter(|rival| rival.name == address || rival.name == "*")
            .collect()
    }

    /// Address and name of each app that would be open, or could be, and the
    /// routers that would do it.
    pub fn opened(&self) -> Vec<(&str, &str, Vec<&Rival>)> {
        self.apps
            .iter()
            .map(|(address, name)| (address.as_str(), name.as_str(), self.opened_by(address)))
            .filter(|(.., by)| self.rivals.is_none() || !by.is_empty())
            .collect()
    }

    /// The names of the apps that would be open, or could be.
    pub fn open(&self) -> Vec<String> {
        let opened = self.opened().into_iter();
        opened.map(|(_, name, _)| name.to_string()).collect()
    }
}

impl Traefik {
    /// `None`: Bottleship has no web address yet.
    pub async fn without(&self) -> Result<Option<Without>, AuthError> {
        let Some(names) = self.read(crate::caddy::proxy_names).await? else {
            return Ok(None);
        };
        Ok(Some(Without {
            rivals: self.open_without().await?,
            domain: names.domain,
            sites: names.websites,
            apps: names
                .apps
                .into_iter()
                .map(|app| (app.address, app.comment_name))
                .collect(),
        }))
    }
}
