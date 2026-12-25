//! What Bottleship asks about the host itself, for its System tab (0.0.6).
//! The link has already checked the allow word; each part checks what it was
//! asked again.

use ghostship_proto::FromGhostship;
use ghostship_proto::system::{SystemAsk, SystemPart, SystemRequest};

use crate::config::Settings;

/// The answer to one question, or a refusal saying why.
pub async fn answer(settings: Settings, asked: SystemRequest, now: i64) -> FromGhostship {
    let id = asked.id;
    let part = match asked.ask {
        SystemAsk::Logs(ask) => {
            blocking(move || crate::journal::lines(&settings.journal, &ask, now))
                .await
                .map(SystemPart::Logs)
        }
        SystemAsk::LogBars(ask) => {
            blocking(move || crate::journal::bars(&settings.journal, &ask, now))
                .await
                .map(SystemPart::LogBars)
        }
        ask @ (SystemAsk::Disks | SystemAsk::Network | SystemAsk::Accounts) => {
            in_time(from_the_bus(&settings, &ask)).await
        }
    };
    match part {
        Ok(part) => FromGhostship::System { id, part },
        Err(message) => FromGhostship::Result {
            id,
            ok: false,
            message,
        },
    }
}

/// How long the host's own services may take.
const BUS_SECONDS: u64 = 20;

async fn in_time<T>(work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::time::timeout(std::time::Duration::from_secs(BUS_SECONDS), work)
        .await
        .unwrap_or_else(|_| Err("this machine's own services didn't answer in time".to_string()))
}

async fn from_the_bus(settings: &Settings, ask: &SystemAsk) -> Result<SystemPart, String> {
    let bus = crate::bus::connect(&settings.system_bus).await?;
    match ask {
        SystemAsk::Disks => crate::host_disks::read(&bus, settings)
            .await
            .map(SystemPart::Disks),
        SystemAsk::Network => crate::host_network::read(&bus)
            .await
            .map(SystemPart::Network),
        SystemAsk::Accounts => crate::host_accounts::read(&bus)
            .await
            .map(SystemPart::Accounts),
        SystemAsk::Logs(_) | SystemAsk::LogBars(_) => {
            Err("the system logs aren't read from the bus".to_string())
        }
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|_| Err("Ghostship couldn't read this".to_string()))
}
