//! Copying one known app's file out of its container, for an import (see
//! [`ghostship_proto::app_files`]). Read through the engine: the app is
//! never stopped or changed. The copy waits in the folder images move
//! through, under the same limits.

use std::path::Path;
use std::time::Duration;

use bollard::Docker;
use bollard::errors::Error;
use bollard::query_parameters::{ContainerArchiveInfoOptions, DownloadFromContainerOptions};
use ghostship_proto::app_files::{App, MAX_BYTES, Part, WORD};
use ghostship_proto::images::MOVE_SECONDS;

use crate::containers::{Target, find};
use crate::images::{end, save};
use crate::inspect::label_lists;

/// A tar file around it.
const AROUND: u64 = 64 * 1024;

pub fn refusal(allowed: &[String]) -> Option<String> {
    (!allowed.iter().any(|word| word == WORD))
        .then(|| format!("this machine doesn't allow \"{WORD}\""))
}

/// Why `target`'s file can't be copied as `app`'s.
fn not_this_one(target: &Target, app: App) -> Option<String> {
    if label_lists(target, "ghostship.deny", WORD) {
        return Some(format!(
            "{}'s label ghostship.deny refuses \"{WORD}\"",
            target.name
        ));
    }
    (!target
        .images
        .iter()
        .any(|image| App::of_image(image) == Some(app)))
    .then(|| format!("{} isn't that app", target.name))
}

/// Copies it; its size, or `None` when the container has no such file.
pub async fn start(
    docker: &Docker,
    data: &Path,
    container: &str,
    app: App,
    part: Part,
    copy: &str,
) -> Result<Option<u64>, String> {
    let target = find(docker, container).await?;
    if let Some(why) = not_this_one(&target, app) {
        return Err(why);
    }
    let place = app.place(part).ok_or("that app has no such file")?;
    let asked = ContainerArchiveInfoOptions {
        path: place.clone(),
    };
    let size = match docker
        .get_container_archive_info(&target.id, Some(asked))
        .await
    {
        Ok(found) => u64::try_from(found.size).unwrap_or(0),
        Err(Error::DockerResponseServerError {
            status_code: 404, ..
        }) => return Ok(None),
        Err(error) => return Err(format!("can't look in {}: {error}", target.name)),
    };
    if size > MAX_BYTES {
        return Err(format!("{}'s file is too big to copy", target.name));
    }
    let slow = docker.clone().with_timeout(Duration::from_secs(600));
    let reading = slow.download_from_container(
        &target.id,
        Some(DownloadFromContainerOptions { path: place }),
    );
    let what = format!("{}'s file", target.name);
    let copied = save(data, copy, size, MAX_BYTES + AROUND, &what, reading).await?;
    // Dropped by then even if Bottleship goes away in between: it can hold
    // passwords.
    let (data, copy) = (data.to_path_buf(), copy.to_string());
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(MOVE_SECONDS)).await;
        end(&data, &copy).await;
    });
    Ok(Some(copied))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn target(image: &str, labels: &[(&str, &str)]) -> Target {
        Target {
            id: "0".repeat(64),
            name: "it".into(),
            images: vec![image.into()],
            labels: labels
                .iter()
                .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
                .collect(),
        }
    }

    #[test]
    fn only_the_app_itself_and_only_when_allowed() {
        assert!(refusal(&["containers".into(), "images".into()]).is_some());
        assert!(refusal(&[WORD.into()]).is_none());
        let kuma = "louislam/uptime-kuma:2";
        assert_eq!(not_this_one(&target(kuma, &[]), App::UptimeKuma), None);
        // Another app's container can't pass for it.
        assert!(not_this_one(&target(kuma, &[]), App::Homarr).is_some());
        assert!(not_this_one(&target("vaultwarden/server", &[]), App::UptimeKuma).is_some());
        let denied = target(kuma, &[("ghostship.deny", "logs, app_files")]);
        assert!(not_this_one(&denied, App::UptimeKuma).is_some());
    }
}
