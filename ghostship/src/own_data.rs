//! Ghostship's own data for this host's settings ([`ghostship_engine::own_data`]).

pub use ghostship_engine::own_data::OwnData;

use crate::config::Settings;

/// Asks the engine once, for one request. Also without `containers`, which
/// is why `docker` may be none: this is Ghostship's own container, and its
/// paths inside it say nothing of the machine's.
pub async fn read(settings: &Settings, docker: Option<&bollard::Docker>, own_id: &str) -> OwnData {
    let made = docker
        .is_none()
        .then(|| crate::containers::connect(&settings.socket).ok())
        .flatten();
    ghostship_engine::own_data::read(docker.or(made.as_ref()), own_id, &settings.data).await
}
