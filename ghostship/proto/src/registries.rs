//! Registry logins kept on the machine (containers C2, spec 4.5). A login
//! goes from Bottleship to Ghostship once and is kept only there, owner-only;
//! nothing Ghostship sends back ever carries the password.

use serde::{Deserialize, Serialize};

/// The feature word in a Ghostship's Hello.
pub const FEATURE_REGISTRIES: &str = "registries";
pub const MAX_LOGINS: usize = 20;
pub const MAX_PASSWORD: usize = 1024;
pub const MAX_USERNAME: usize = 256;
/// The longest registry address kept (host and port).
pub const MAX_REGISTRY: usize = 253 + 6;
/// The longest last result kept.
pub const MAX_RESULT: usize = 200;

/// Add or replace the login for one registry; needs `registries`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryLoginRequest {
    pub id: u64,
    pub at: i64,
    pub registry: String,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for RegistryLoginRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegistryLoginRequest")
            .field("id", &self.id)
            .field("at", &self.at)
            .field("registry", &self.registry)
            .field("username", &self.username)
            .field("password", &"hidden")
            .finish()
    }
}

/// Forget the login Bottleship added for one registry; needs `registries`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryForgetRequest {
    pub id: u64,
    pub at: i64,
    pub registry: String,
}

/// One login as Bottleship sees it: never the password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryLogin {
    pub registry: String,
    pub username: String,
    /// From the machine's own `auth.json` (`GHOSTSHIP_REGISTRY_AUTH`): shown,
    /// never changed or forgotten from Bottleship.
    #[serde(default, skip_serializing_if = "crate::updates::is_false")]
    pub from_host_file: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_result: Option<String>,
}

/// A registry as host and port only, lower case; Docker Hub's names are all
/// `docker.io`. A scheme is dropped; a path, a user or anything odd is not a
/// registry.
pub fn normal_registry(text: &str) -> Option<String> {
    let text = text.trim();
    let text = text.strip_prefix("https://").unwrap_or(text);
    let text = text.strip_suffix('/').unwrap_or(text).to_ascii_lowercase();
    // Docker's own auth.json names Docker Hub by its old API address.
    if text == "index.docker.io/v1" {
        return Some("docker.io".to_string());
    }
    if text.is_empty() || text.len() > MAX_REGISTRY || text.contains(['/', '@', '?', '#']) {
        return None;
    }
    let (host, port) = match text.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (text.as_str(), None),
    };
    if let Some(port) = port
        && (port.is_empty() || port.len() > 5 || port.parse::<u16>().ok().is_none_or(|p| p == 0))
    {
        return None;
    }
    let host_ok = !host.is_empty()
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if !host_ok {
        return None;
    }
    if matches!(
        host,
        "docker.io" | "index.docker.io" | "registry-1.docker.io"
    ) && port.is_none()
    {
        return Some("docker.io".to_string());
    }
    Some(text)
}

#[cfg(test)]
#[path = "registries_tests.rs"]
mod tests;
