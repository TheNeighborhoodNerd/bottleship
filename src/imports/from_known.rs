//! A file an import knows by name, brought from the folder a host gave for
//! it (2026-12-25). See [`ghostship_proto::import_files`].
//!
//! A host is asked for a file by the number it gave, never by a path. Which
//! path a number stood for is remembered here, for Activity: what a browser
//! sends back is only the number.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use ghostship_proto::images::{PAGE_BYTES, move_ok};
use ghostship_proto::import_files::{
    Done, Found, KEEP_SECONDS, List, MAX_FOUND, MAX_PATH, Part, is_database, name_ok,
};

use super::from_host::{Copied, Problem, put_together};
use crate::machines::Hub;

/// Pages asked for at once.
const AT_ONCE: usize = 4;
/// Numbers remembered, of all hosts.
const MAX_SEEN: usize = 10_000;

/// A number is one host's.
type Place = (String, String);

struct Seen {
    list: List,
    path: String,
    size: u64,
    at: Instant,
}

static SEEN: Mutex<Option<HashMap<Place, Seen>>> = Mutex::new(None);

/// What a host found, made safe to show, and remembered.
pub fn keep(machine: &str, list: List, mut files: Vec<Found>) -> Vec<Found> {
    files.truncate(MAX_FOUND);
    files.retain(|file| {
        move_ok(&file.number) && file.path.len() <= MAX_PATH && file.path.split('/').all(name_ok)
    });
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    let seen = seen.get_or_insert_default();
    seen.retain(|_, one| one.at.elapsed() < Duration::from_secs(KEEP_SECONDS));
    if seen.len() + files.len() > MAX_SEEN {
        seen.clear();
    }
    for file in &files {
        seen.insert(
            (machine.to_string(), file.number.clone()),
            Seen {
                list,
                path: file.path.clone(),
                size: file.size,
                at: Instant::now(),
            },
        );
    }
    files
}

/// The path a host's number stands for, and the size it had, if it was shown
/// for this import lately.
pub fn file_of(machine: &str, list: List, number: &str) -> Option<(String, u64)> {
    let seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    seen.as_ref()?
        .get(&(machine.to_string(), number.to_string()))
        .filter(|one| one.list == list && one.at.elapsed() < Duration::from_secs(KEEP_SECONDS))
        .map(|one| (one.path.clone(), one.size))
}

/// Copies the file here. To be run in a task of its own, so the host is
/// always told to drop its copy. `left`: done once nobody waits for the file
/// any more; the rest of it isn't read then.
pub async fn fetch(
    hub: &Hub,
    data_dir: &Path,
    machine: &str,
    list: List,
    number: &str,
    path: &str,
    left: impl Future<Output = ()>,
) -> Result<Copied, Problem> {
    let copied = Copied::new(data_dir)?;
    let answer = hub.import_file_copy(machine, number).await?;
    let Done::Copied { copy, size, log } = answer else {
        return Err(match answer {
            Done::No { why } => Problem::Refused(why),
            _ => Problem::Odd,
        });
    };
    let from = Source {
        hub,
        machine,
        copy: &copy,
        into: copied.folder(),
    };
    let read = async {
        if size.saturating_add(log.unwrap_or(0)) > list.most(path) {
            return Err(Problem::Odd);
        }
        from.part(Part::File, "file", size).await?;
        if let Some(log) = log {
            from.part(Part::Log, "file-wal", log).await?;
        }
        Ok(())
    };
    let read = tokio::select! {
        biased;
        () = left => Err(Problem::Left),
        read = read => read,
    };
    hub.import_file_end(machine, &copy).await;
    read?;
    if is_database(path) {
        let file = copied.path();
        // One that isn't a database at all is for the import to refuse, in
        // its own words.
        let whole = tokio::task::spawn_blocking(move || !sqlite(&file) || put_together(&file))
            .await
            .map_err(|_| Problem::Odd)?;
        if !whole {
            return Err(Problem::Odd);
        }
    }
    Ok(copied)
}

fn sqlite(path: &Path) -> bool {
    use std::io::Read;
    let mut start = [0; 16];
    std::fs::File::open(path).is_ok_and(|mut file| file.read_exact(&mut start).is_ok())
        && crate::upload_db::looks_like_sqlite(&start)
}

struct Source<'a> {
    hub: &'a Hub,
    machine: &'a str,
    copy: &'a str,
    into: &'a Path,
}

impl Source<'_> {
    async fn part(&self, part: Part, name: &str, size: u64) -> Result<(), Problem> {
        use tokio::io::AsyncWriteExt;
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.into.join(name))
            .await?;
        let whole = PAGE_BYTES as u64;
        let mut pages = futures_util::stream::iter(0..size.div_ceil(whole))
            .map(|number| self.page(part, number * whole, size))
            .buffered(AT_ONCE);
        while let Some(page) = pages.next().await {
            file.write_all(&page?).await?;
        }
        file.flush().await?;
        Ok(())
    }

    /// The page at `offset`, as long as it should be.
    async fn page(&self, part: Part, offset: u64, size: u64) -> Result<Vec<u8>, Problem> {
        let page = self
            .hub
            .import_file_page(self.machine, self.copy, part, offset)
            .await?;
        if page.len() as u64 == (size - offset).min(PAGE_BYTES as u64) {
            Ok(page)
        } else {
            Err(Problem::Odd)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bigger file would come over only to be refused here.
    #[test]
    fn a_host_gives_as_much_as_the_import_reads() {
        for (list, path, most) in [
            (List::Kuma, "kuma.db", crate::uptime::kuma::MAX_DB_BYTES),
            (List::Beszel, "data.db", crate::imports::beszel::MAX_BYTES),
            (
                List::Services,
                "services.yaml",
                crate::homepage::MAX_BYTES as u64,
            ),
            (
                List::Services,
                "appdata/db/db.sqlite",
                crate::homepage::homarr_db::MAX_BYTES as u64,
            ),
            (
                List::Caddy,
                "Caddyfile",
                crate::caddy::bring::MAX_BYTES as u64,
            ),
            (
                List::Stacks,
                "compose.yaml",
                crate::imports::portainer::MAX_FILE as u64,
            ),
            (
                List::Alerts,
                "notifications.yml",
                crate::imports::dozzle::MAX_BYTES as u64,
            ),
            (
                List::Homelable,
                "homelab.db",
                crate::imports::homelable::MAX_BYTES as u64,
            ),
        ] {
            assert_eq!(list.most(path), most, "{path}");
        }
    }

    #[test]
    fn a_number_stands_for_a_path_on_one_host_for_one_import() {
        let file = |number: &str, path: &str| Found {
            number: number.repeat(32),
            path: path.into(),
            size: 1,
            changed: 0,
        };
        let kept = keep(
            "known-test",
            List::Stacks,
            vec![
                file("a", "media/compose.yaml"),
                // Not what a Ghostship of ours sends.
                file("b", "a\u{202e}b/compose.yaml"),
                file("c", "../compose.yaml"),
                file("x", "odd/compose.yaml"),
                file("d", &"long".repeat(MAX_PATH)),
            ],
        );
        assert_eq!(kept.len(), 1);
        let number = "a".repeat(32);
        assert_eq!(
            file_of("known-test", List::Stacks, &number),
            Some(("media/compose.yaml".to_string(), 1))
        );
        assert_eq!(file_of("known-test", List::Caddy, &number), None);
        assert_eq!(file_of("another", List::Stacks, &number), None);
        assert_eq!(file_of("known-test", List::Stacks, &"c".repeat(32)), None);
    }
}
