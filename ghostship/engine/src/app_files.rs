//! Copying one known app's file out of its container, for an import (see
//! [`ghostship_proto::app_files`]). Read through the engine: the app is
//! never stopped or changed. The copy waits in the folder images move
//! through, under the same limits.

use std::path::Path;
use std::time::Duration;

use bollard::Docker;
use bollard::errors::Error;
use bollard::query_parameters::{ContainerArchiveInfoOptions, DownloadFromContainerOptions};
use futures_util::StreamExt;
use ghostship_proto::app_files::{App, MAX_BYTES, Part, WORD};
use ghostship_proto::images::MOVE_SECONDS;

use crate::containers::{Target, find};
use crate::images::{end, save};
use crate::inspect::label_lists;
use crate::still::{BUSY, JOURNAL_START, Look, PAUSE, TRIES, in_use, still};

/// A tar file around it.
const AROUND: u64 = 64 * 1024;
/// As much of a journal's tar file as is read to find how it starts.
const JOURNAL_READ: usize = 16 * 1024;
/// A tar file comes in blocks of this many bytes.
const BLOCK: usize = 512;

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
    let from = Source {
        docker,
        target: &target,
        place: &place,
    };
    let copied = if app.is_database() && part == Part::File {
        from.whole_database(data, copy).await?
    } else {
        match from.about("").await? {
            Some((size, _)) => Some(from.copy(data, copy, size).await?),
            None => None,
        }
    };
    let Some(copied) = copied else {
        return Ok(None);
    };
    // Dropped by then even if Bottleship goes away in between: it can hold
    // passwords.
    let (data, copy) = (data.to_path_buf(), copy.to_string());
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(MOVE_SECONDS)).await;
        end(&data, &copy).await;
    });
    Ok(Some(copied))
}

/// One file of a container.
struct Source<'a> {
    docker: &'a Docker,
    target: &'a Target,
    place: &'a str,
}

impl Source<'_> {
    /// The size of the file with this `ending` and when it was last written;
    /// `None` when there is none.
    async fn about(&self, ending: &str) -> Result<Option<(u64, Option<String>)>, String> {
        let asked = ContainerArchiveInfoOptions {
            path: [self.place, ending].concat(),
        };
        match self
            .docker
            .get_container_archive_info(&self.target.id, Some(asked))
            .await
        {
            Ok(found) => Ok(Some((
                u64::try_from(found.size).unwrap_or(0),
                found.modification_time,
            ))),
            Err(Error::DockerResponseServerError {
                status_code: 404, ..
            }) => Ok(None),
            Err(error) => Err(format!("can't look in {}: {error}", self.target.name)),
        }
    }

    async fn copy(&self, data: &Path, copy: &str, size: u64) -> Result<u64, String> {
        if size > MAX_BYTES {
            return Err(format!("{}'s file is too big to copy", self.target.name));
        }
        let slow = self.docker.clone().with_timeout(Duration::from_secs(600));
        let reading = slow.download_from_container(
            &self.target.id,
            Some(DownloadFromContainerOptions {
                path: self.place.to_string(),
            }),
        );
        let what = format!("{}'s file", self.target.name);
        save(data, copy, size, MAX_BYTES + AROUND, &what, reading).await
    }

    /// Copies a database, again if its app wrote to it meanwhile (see
    /// [`crate::still`]).
    async fn whole_database(&self, data: &Path, copy: &str) -> Result<Option<u64>, String> {
        for again in 0..TRIES {
            if again > 0 {
                tokio::time::sleep(PAUSE).await;
            }
            let Some(before) = self.look().await? else {
                return Ok(None);
            };
            let copied = self.copy(data, copy, before.size).await?;
            match self.look().await {
                Ok(Some(after)) if still(&before, &after) => return Ok(Some(copied)),
                Ok(_) => end(data, copy).await,
                Err(why) => {
                    end(data, copy).await;
                    return Err(why);
                }
            }
        }
        Err(BUSY.to_string())
    }

    async fn look(&self) -> Result<Option<Look<Option<String>>>, String> {
        // The journal first: one that ends after this has changed the file.
        let journal = match self.about("-journal").await? {
            Some((1.., _)) => self.journal_in_use().await?,
            _ => false,
        };
        let log = self.about("-wal").await?.is_some();
        Ok(self.about("").await?.map(|(size, modified)| Look {
            size,
            modified,
            log,
            journal,
        }))
    }

    async fn journal_in_use(&self) -> Result<bool, String> {
        let mut reading = std::pin::pin!(self.docker.download_from_container(
            &self.target.id,
            Some(DownloadFromContainerOptions {
                path: [self.place, "-journal"].concat(),
            }),
        ));
        let mut tar = Vec::new();
        while tar.len() < JOURNAL_READ
            && let Some(chunk) = reading.next().await
        {
            match chunk {
                Ok(bytes) => tar.extend_from_slice(&bytes),
                // Gone since: the change it was for is over.
                Err(Error::DockerResponseServerError {
                    status_code: 404, ..
                }) => return Ok(false),
                Err(error) => {
                    return Err(format!("can't look in {}: {error}", self.target.name));
                }
            }
        }
        // One that can't be made out counts as in use.
        Ok(file_start(&tar).is_none_or(in_use))
    }
}

/// How the first plain file of a tar file starts.
fn file_start(tar: &[u8]) -> Option<&[u8]> {
    let mut at = 0_usize;
    loop {
        let head = tar.get(at..at.checked_add(BLOCK)?)?;
        let inside = at + BLOCK;
        if matches!(head.get(156), Some(b'0' | 0)) {
            return tar.get(inside..inside + JOURNAL_START);
        }
        // More about the file, before the file itself.
        let digits = std::str::from_utf8(head.get(124..136)?).ok()?;
        let size = usize::from_str_radix(digits.trim_matches(['\0', ' ']), 8).ok()?;
        at = inside.checked_add(size.checked_next_multiple_of(BLOCK)?)?;
    }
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

    #[test]
    fn a_journals_start_is_found_in_what_the_engine_sends() {
        let block = |kind: u8, size: &str| {
            let mut block = vec![0u8; BLOCK];
            block[156] = kind;
            block[124..124 + size.len()].copy_from_slice(size.as_bytes());
            block
        };
        let plain = [block(b'0', "00000001000"), b"journal!and more".to_vec()].concat();
        assert_eq!(file_start(&plain), Some(b"journal!".as_slice()));
        // With a long form of its name or time before it.
        let long = [block(b'x', "00000000012"), vec![b'-'; BLOCK], plain.clone()].concat();
        assert_eq!(file_start(&long), Some(b"journal!".as_slice()));
        // A folder, a cut one, nonsense, nothing.
        assert_eq!(file_start(&block(b'5', "00000000000")), None);
        assert_eq!(file_start(&plain[..BLOCK + 3]), None);
        assert_eq!(file_start(&block(b'x', "77777777777")), None);
        assert_eq!(file_start(&block(b'x', "what")), None);
        assert_eq!(file_start(&[]), None);
    }
}
