//! How Bottleship asks an app for a widget's lines: through the integration
//! engine (step 30, [`crate::integrations`]), with the app's data file.

use super::{Line, Problem};
use crate::fetch::AppAddress;

/// Where an app is, and the one certificate the admin confirmed for it, if
/// any (an `https://` app connection with its own certificate, step 29).
pub struct Target {
    pub address: AppAddress,
    pub trusted: Option<Vec<u8>>,
}

/// Asks an app with its integration (`None`: switched off or no longer
/// available, said on the tile).
pub async fn read_from(
    integration: Option<&crate::integrations::Integration>,
    address: &Target,
    secret: Option<&str>,
    now: i64,
) -> Result<Vec<Line>, Problem> {
    // Step 30: apps are data files read by the integration engine; step 31:
    // built in or from a plugin (crate::integrations::registry).
    let Some(integration) = integration else {
        return Err(Problem::Unavailable);
    };
    crate::integrations::run(integration, address, secret, now)
        .await
        .map(without_pictures)
}

/// The older per-item widgets draw no pictures, so their stored lines
/// never keep a picture's path (review, 2026-11-30).
fn without_pictures(lines: Vec<Line>) -> Vec<Line> {
    lines
        .into_iter()
        .map(|line| line.with_picture(None))
        .collect()
}

/// [`read_from`], with the read's summary numbers for the history (step
/// 49b).
pub async fn read_with_numbers(
    integration: Option<&crate::integrations::Integration>,
    address: &Target,
    secret: Option<&str>,
    now: i64,
) -> Result<(Vec<Line>, crate::history::Kept), Problem> {
    let Some(integration) = integration else {
        return Err(Problem::Unavailable);
    };
    crate::integrations::run_all(integration, address, secret, now, None)
        .await
        .map(|found| {
            let kept = crate::history::Kept {
                file: format!("{} {}", integration.key, integration.version),
                numbers: found.numbers,
            };
            (without_pictures(found.lines), kept)
        })
}
