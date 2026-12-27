//! Whether a container or pod name is taken, asked of Podman before a quadlet
//! unit is written or started. Quadlet runs `podman run`, `pod create` and
//! `kube play` with `--replace`, which first removes whatever has the name,
//! stopped or not (Podman 5.4.2, `cmd/podman/containers/create.go`,
//! `cmd/podman/pods/create.go`, `pkg/domain/infra/abi/play.go`).

use std::path::Path;

use ghostship_proto::protected::is_protected_image;
use serde_json::Value;

/// The label Podman puts on what a systemd unit makes: that unit's name.
const UNIT_LABEL: &str = "PODMAN_SYSTEMD_UNIT";
const PROJECT_LABEL: &str = "com.docker.compose.project";

/// What has a name now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Holder {
    /// The systemd unit that made it.
    pub unit: Option<String>,
    /// The compose project that made it.
    pub project: Option<String>,
    /// Its name is another: the asked one is the start of its id.
    pub by_id: bool,
    /// Bottleship, Caddy, Ghostship or one marked protected.
    pub protected: bool,
}

/// Who holds a name. Podman, or a stand-in in tests.
#[allow(async_fn_in_trait)]
pub trait Holders {
    /// `Ok(None)`: the name is free. `Err`: it couldn't be asked.
    async fn holder(&self, pod: bool, name: &str) -> Result<Option<Holder>, String>;

    /// Whether what answers isn't Podman at all: no quadlet unit replaces
    /// its containers, and a name can't be checked there.
    async fn is_another_engine(&self) -> bool {
        false
    }
}

/// Podman, at the socket Ghostship uses: its account's names, as its units'.
#[derive(Debug, Clone, Copy)]
pub struct Podman<'a> {
    pub socket: &'a str,
}

const UNANSWERED: &str = "Podman didn't answer";
const NOT_PODMAN: &str = "the engine Ghostship is connected to here isn't Podman";

impl Podman<'_> {
    async fn ask(&self, path: &str) -> Result<(u16, Vec<u8>), String> {
        let socket = Path::new(self.socket.trim_start_matches("unix://"));
        crate::libpod::get_with_status(socket, path)
            .await
            .map_err(|_| UNANSWERED.to_string())
    }

    /// The container by this name as Podman shows it, `None` when there is none.
    async fn container(&self, name: &str) -> Result<Option<Value>, String> {
        let (status, body) = self.ask(&format!("containers/{name}/json")).await?;
        match status {
            200 => parsed(&body).map(Some),
            404 => Ok(None),
            _ => Err(UNANSWERED.to_string()),
        }
    }

    /// Docker says 404 to every one of Podman's own paths, so "none by that
    /// name" counts only from an engine that has them.
    async fn confirmed_free(&self) -> Result<Option<Holder>, String> {
        match self.ask("version").await?.0 {
            200 => Ok(None),
            404 => Err(NOT_PODMAN.to_string()),
            _ => Err(UNANSWERED.to_string()),
        }
    }
}

fn parsed(body: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(body).map_err(|_| "Podman's answer couldn't be read".to_string())
}

/// `found`: what Podman showed for `name`; `labels`: its labels in it.
fn holder_of(found: &Value, labels: &Value, name: &str) -> Holder {
    let label = |wanted: &str| labels[wanted].as_str().map(str::to_string);
    Holder {
        unit: label(UNIT_LABEL),
        project: label(PROJECT_LABEL),
        by_id: found["Name"]
            .as_str()
            .is_some_and(|real| real.trim_start_matches('/') != name),
        protected: label("ghostship.protected")
            .is_some_and(|value| !value.trim().eq_ignore_ascii_case("false"))
            || found["ImageName"].as_str().is_some_and(is_protected_image),
    }
}

/// Podman's own rule for a name. Anything else names nothing, and isn't put
/// in a request's path.
fn can_be_a_name(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

impl Holders for Podman<'_> {
    /// Something that has none of Podman's paths: Docker.
    async fn is_another_engine(&self) -> bool {
        matches!(self.ask("version").await, Ok((404, _)))
    }

    async fn holder(&self, pod: bool, name: &str) -> Result<Option<Holder>, String> {
        if !can_be_a_name(name) {
            return Ok(None);
        }
        if !pod {
            return match self.container(name).await? {
                Some(found) => Ok(Some(holder_of(&found, &found["Config"]["Labels"], name))),
                None => self.confirmed_free().await,
            };
        }
        let (status, body) = self.ask(&format!("pods/{name}/json")).await?;
        match status {
            200 => {
                let found = parsed(&body)?;
                let mut holder = holder_of(&found, &found["Labels"], name);
                // A `kube play` pod has its unit on its containers only.
                if holder.unit.is_none()
                    && let Some(infra) = found["InfraContainerID"].as_str()
                    && can_be_a_name(infra)
                    && let Some(shown) = self.container(infra).await?
                {
                    holder.unit = shown["Config"]["Labels"][UNIT_LABEL]
                        .as_str()
                        .map(str::to_string);
                }
                Ok(Some(holder))
            }
            404 => self.confirmed_free().await,
            _ => Err(UNANSWERED.to_string()),
        }
    }
}

/// One name about to be asked of the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    /// What asks for it: a quadlet file, or a unit.
    pub by: String,
    pub pod: bool,
    pub name: String,
    /// The units whose container or pod of this name is the asker's own,
    /// and so is replaced as ever.
    pub units: Vec<String>,
    /// The compose project the file was converted from: that project's
    /// container of this name is what the file takes over.
    pub project: Option<String>,
}

pub const fn kind_word(pod: bool) -> &'static str {
    if pod { "pod" } else { "container" }
}

/// Why the first of these names isn't free for who asks, or nothing.
pub async fn refusal(holders: &impl Holders, claims: &[Claim]) -> Option<String> {
    if claims.is_empty() || holders.is_another_engine().await {
        return None;
    }
    for claim in claims {
        let Claim { by, pod, name, .. } = claim;
        let kind = kind_word(*pod);
        // Filled in only as the unit runs, or written with escapes.
        if name.contains(['$', '\\', '"', '\'']) {
            return Some(format!(
                "{by}: Ghostship can't tell which {kind} name \"{name}\" will be, so can't check it is free. Write the name out."
            ));
        }
        match holders.holder(*pod, name).await {
            Ok(None) => {}
            Ok(Some(holder)) => {
                let own = holder
                    .unit
                    .as_ref()
                    .is_some_and(|unit| claim.units.contains(unit));
                let converted = holder.project.is_some()
                    && holder.project == claim.project
                    && !holder.protected;
                if !own && !converted {
                    if holder.by_id {
                        return Some(format!(
                            "{by}: the id of a {kind} on this machine starts with \"{name}\", so Podman takes that {kind} for one of this name, and starting this would replace it. Pick another name."
                        ));
                    }
                    return Some(format!(
                        "{by}: there is already a {kind} named \"{name}\" on this machine, and starting this would replace it. Pick another name, or remove that {kind} first."
                    ));
                }
            }
            Err(why) => {
                return Some(format!(
                    "{by}: Ghostship couldn't ask whether the {kind} name \"{name}\" is taken ({why}), and starting it would replace a {kind} of that name."
                ));
            }
        }
    }
    None
}

#[cfg(test)]
#[path = "taken_tests.rs"]
mod tests;
