//! Portainer's stacks: from its backup (a `.tar.gz` of its data folder), or
//! one compose file. Of the backup only `compose/<n>/…` files are looked
//! at: its database, keys and certificates are passed over unread, and
//! nothing is unpacked to the disk.

use std::collections::BTreeMap;
use std::io::Read;

use super::words;

/// The biggest file taken: a backup holds Portainer's whole database.
pub const MAX_UPLOAD: usize = 64 * 1024 * 1024;
/// The most read out of a backup, so a small file can't keep the server busy
/// for long (the rest of a backup is mostly its database).
const MAX_UNPACKED: u64 = 1024 * 1024 * 1024;
/// The biggest compose or variables file.
pub const MAX_FILE: usize = ghostship_proto::stacks::MAX_WRITE_BYTES;
/// The most stacks listed.
pub const MAX_STACKS: usize = 100;
/// A tar file comes in blocks of this many bytes.
const BLOCK: usize = 512;

/// One stack found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its number in Portainer, or the uploaded file's name.
    pub from: String,
    /// What to call it here: its own `name:`, else its first service.
    pub name: String,
    pub compose: String,
    /// Its variables, as Portainer kept them beside it.
    pub env: String,
    pub services: Vec<String>,
    /// Longer than a stack's files may be: listed, but can't be opened.
    pub too_big: bool,
}

/// The stacks in an uploaded file, or why there are none, in words for the
/// page.
pub fn read(file_name: &str, bytes: &[u8]) -> Result<Vec<Found>, &'static str> {
    if bytes.starts_with(&[0x1f, 0x8b]) {
        return backup(flate2::read::GzDecoder::new(bytes).take(MAX_UNPACKED));
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Err(words::STACKS_LOCKED);
    };
    if text.len() > MAX_FILE {
        return Err(words::STACK_TOO_BIG);
    }
    match services(text) {
        Some((name, services)) => Ok(vec![Found {
            from: file_name.chars().take(60).collect(),
            name,
            compose: text.to_owned(),
            env: String::new(),
            services,
            too_big: false,
        }]),
        None => Err(words::STACKS_NOT_READ),
    }
}

/// A compose file's own name (or its first service's) and its services;
/// `None` when it isn't one. A file that uses YAML's anchors is still one:
/// its services just aren't listed.
fn services(text: &str) -> Option<(String, Vec<String>)> {
    let file = match super::yaml(text) {
        Ok(file) => file,
        Err(crate::homepage::Refused::Aliases) if text.contains("services:") => {
            return Some((String::new(), Vec::new()));
        }
        Err(_) => return None,
    };
    let services: Vec<String> = file["services"]
        .as_hash()?
        .keys()
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect();
    let name = file["name"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| services.first().cloned())
        .unwrap_or_default();
    (!services.is_empty()).then_some((name, services))
}

/// The files of one stack: the newest version of each.
#[derive(Default)]
struct Files {
    compose: Option<(u64, String)>,
    env: Option<(u64, String)>,
    too_big: bool,
}

/// Which stack a path in the backup belongs to, its version, and whether it
/// is the compose file (`true`) or the variables.
fn place(path: &str) -> Option<(u64, u64, bool)> {
    let mut parts = path.trim_start_matches("./").split('/').peekable();
    // Portainer puts everything in a folder of its own in some versions.
    while parts.next_if(|part| *part != "compose").is_some() {}
    parts.next()?;
    let stack: u64 = parts.next()?.parse().ok()?;
    let mut file = parts.next()?;
    let mut version = 0;
    if let Some(number) = file.strip_prefix('v').and_then(|rest| rest.parse().ok()) {
        version = number;
        file = parts.next()?;
    }
    if parts.next().is_some() {
        return None;
    }
    let compose = matches!(
        file,
        "docker-compose.yml" | "docker-compose.yaml" | "compose.yml" | "compose.yaml"
    );
    (compose || file == "stack.env").then_some((stack, version, compose))
}

fn backup(mut tar: impl Read) -> Result<Vec<Found>, &'static str> {
    let mut stacks: BTreeMap<u64, Files> = BTreeMap::new();
    let mut entries = 0usize;
    let mut block = [0u8; BLOCK];
    while tar.read_exact(&mut block).is_ok() {
        // An empty block ends the archive.
        if block.iter().all(|byte| *byte == 0) {
            break;
        }
        let Some(size) = size(&block) else {
            return Err(words::STACKS_LOCKED);
        };
        entries += 1;
        let padded = size.div_ceil(BLOCK as u64) * BLOCK as u64;
        let wanted = path(&block).as_deref().and_then(place);
        if let Some((number, version, compose)) = wanted
            && (stacks.contains_key(&number) || stacks.len() < MAX_STACKS)
        {
            let files = stacks.entry(number).or_default();
            if size > MAX_FILE as u64 {
                files.too_big |= compose;
            } else {
                let mut text = vec![0u8; usize::try_from(padded).unwrap_or(0)];
                if tar.read_exact(&mut text).is_err() {
                    break;
                }
                text.truncate(usize::try_from(size).unwrap_or(0));
                if let Ok(text) = String::from_utf8(text) {
                    let kept = if compose {
                        &mut files.compose
                    } else {
                        &mut files.env
                    };
                    if kept.as_ref().is_none_or(|(before, _)| *before <= version) {
                        *kept = Some((version, text));
                    }
                }
                continue;
            }
        }
        let skipped = std::io::copy(&mut (&mut tar).take(padded), &mut std::io::sink());
        if skipped.ok() != Some(padded) {
            break;
        }
    }
    if entries == 0 {
        return Err(words::STACKS_LOCKED);
    }
    let found: Vec<Found> = stacks
        .into_iter()
        .filter_map(|(number, files)| {
            let compose = files.compose.map(|(_, text)| text).unwrap_or_default();
            let (name, services) = if files.too_big {
                (String::new(), Vec::new())
            } else {
                services(&compose)?
            };
            Some(Found {
                from: number.to_string(),
                name,
                compose,
                env: files.env.map(|(_, text)| text).unwrap_or_default(),
                services,
                too_big: files.too_big,
            })
        })
        .collect();
    if found.is_empty() {
        return Err(words::STACKS_NONE);
    }
    Ok(found)
}

/// The size of a tar entry: octal digits, or (for a file of 8 GB and up) a
/// form Portainer's backups never need, which is refused.
fn size(block: &[u8; BLOCK]) -> Option<u64> {
    if block.get(257..262) != Some(b"ustar".as_slice()) {
        return None;
    }
    let digits = std::str::from_utf8(block.get(124..136)?).ok()?;
    u64::from_str_radix(digits.trim_matches(['\0', ' ']), 8).ok()
}

/// A plain file's path (`prefix/name`); `None` for folders and links.
fn path(block: &[u8; BLOCK]) -> Option<String> {
    if !matches!(block.get(156), Some(b'0' | 0)) {
        return None;
    }
    let text = |from: usize, to: usize| {
        let field = block.get(from..to)?;
        let end = field.iter().position(|byte| *byte == 0);
        std::str::from_utf8(field.get(..end.unwrap_or(field.len()))?).ok()
    };
    let (name, prefix) = (text(0, 100)?, text(345, 500)?);
    Some(if prefix.is_empty() {
        name.to_owned()
    } else {
        [prefix, "/", name].concat()
    })
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use std::io::Write;

    /// A backup as Portainer makes it, with these files.
    pub(crate) fn a_backup(files: &[(&str, &str)]) -> Vec<u8> {
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        for (path, text) in files {
            let mut block = [0u8; BLOCK];
            block[..path.len()].copy_from_slice(path.as_bytes());
            let size = format!("{:011o}\0", text.len());
            block[124..136].copy_from_slice(size.as_bytes());
            block[156] = b'0';
            block[257..263].copy_from_slice(b"ustar\0");
            gzip.write_all(&block).unwrap();
            let mut body = text.as_bytes().to_vec();
            body.resize(text.len().div_ceil(BLOCK) * BLOCK, 0);
            gzip.write_all(&body).unwrap();
        }
        gzip.write_all(&[0u8; 2 * BLOCK]).unwrap();
        gzip.finish().unwrap()
    }

    #[test]
    fn a_backup_gives_its_stacks_and_nothing_else() {
        let file = a_backup(&[
            ("portainer.db", "PRIVATE"),
            ("compose/3/docker-compose.yml", "services:\n  old: {}\n"),
            (
                "compose/3/v1/docker-compose.yml",
                "services:\n  older: {}\n",
            ),
            (
                "compose/3/v2/docker-compose.yml",
                "services:\n  web:\n    image: nginx\n  db: {}\n",
            ),
            ("compose/3/v2/stack.env", "PORT=80\n"),
            (
                "compose/4/docker-compose.yml",
                "name: music\nservices:\n  a: {}\n",
            ),
            ("compose/5/docker-compose.yml", "just text"),
            ("portainer.key", "PRIVATE"),
        ]);
        let found = read("backup.tar.gz", &file).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(
            (found[0].from.as_str(), found[0].name.as_str()),
            ("3", "web")
        );
        assert_eq!(found[0].services, ["web", "db"]);
        assert_eq!(found[0].env, "PORT=80\n");
        assert_eq!(found[1].name, "music");
        assert!(!format!("{found:?}").contains("PRIVATE"));
    }

    #[test]
    fn one_compose_file_is_one_stack() {
        let found = read("media.yml", b"services:\n  jellyfin: {}\n").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].from, "media.yml");
        // Anchors are fine: only the list of services is left out.
        let anchors = b"x-a: &a {restart: always}\nservices:\n  one:\n    <<: *a\n";
        assert!(read("a.yml", anchors).unwrap()[0].services.is_empty());
    }

    #[test]
    fn other_files_are_refused() {
        assert_eq!(read("a", b"- a\n- b\n"), Err(words::STACKS_NOT_READ));
        // A backup with a password is bytes that say nothing.
        assert_eq!(read("a", &[0x9d, 0xff, 1, 2]), Err(words::STACKS_LOCKED));
        assert_eq!(
            read("a", &a_backup(&[("portainer.db", "x")])),
            Err(words::STACKS_NONE)
        );
        let cut = &a_backup(&[("compose/1/docker-compose.yml", "services:\n  a: {}\n")])[..20];
        assert_eq!(read("a", cut), Err(words::STACKS_LOCKED));
    }
}
