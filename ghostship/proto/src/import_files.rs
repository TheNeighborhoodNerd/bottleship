//! Files an import knows by name, found below one folder the host gave
//! Ghostship for it (2026-12-25), so nobody has to carry them to their own
//! computer first. Needs [`WORD`], which only the host's own
//! `GHOSTSHIP_ALLOW` can give, and that folder, mounted read-only: such
//! files can hold passwords.
//!
//! Bottleship names a list ([`List`]) and gets what was found, each with a
//! random number. It asks for a file by that number, which is good for
//! [`KEEP_SECONDS`] and for that connection. It never sends a path or a
//! name: where a file is, Ghostship remembers itself, and paths go to
//! Bottleship only to be shown.

use serde::{Deserialize, Serialize};

use crate::images::move_ok;

pub const WORD: &str = "import_files";
pub const FEATURE: &str = "import_files";
/// The folder the host gives.
pub const FOLDER: &str = "/import/opt";
/// It is allowed for this long after Ghostship started.
pub const ALLOWED_SECONDS: u64 = 24 * 60 * 60;
/// How long a number, and a copy nobody reads any more, is kept.
pub const KEEP_SECONDS: u64 = 5 * 60;
/// Limits of one search. Folders below the given one:
pub const MAX_DEPTH: usize = 4;
pub const MAX_IN_FOLDER: usize = 1_000;
pub const MAX_NAMES: usize = 20_000;
pub const MAX_FOUND: usize = 200;
pub const SEARCH_SECONDS: u64 = 10;
/// All the paths of one answer, which has to fit in one message.
pub const MAX_PATHS: usize = 16 * 1024;
pub const MAX_PATH: usize = 240;
/// Files copied in an hour.
pub const MAX_AN_HOUR: usize = 30;
/// Searches in an hour. One look at the window is one on every host.
pub const MAX_LOOKS: usize = 120;
/// A database and its log together.
pub const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// What an import reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum List {
    Kuma,
    Services,
    Caddy,
    Stacks,
    Alerts,
    Homelable,
    Beszel,
}

impl List {
    pub const ALL: [Self; 7] = [
        Self::Kuma,
        Self::Services,
        Self::Caddy,
        Self::Stacks,
        Self::Alerts,
        Self::Homelable,
        Self::Beszel,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Self::Kuma => "kuma",
            Self::Services => "services",
            Self::Caddy => "caddy",
            Self::Stacks => "stacks",
            Self::Alerts => "alerts",
            Self::Homelable => "homelable",
            Self::Beszel => "beszel",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|list| list.word() == word)
    }

    /// Whether this import knows the file at `path` (its folders and its
    /// name, from the given folder on). Names other apps use too count only
    /// in the app's own folder, or where they are when only that folder was
    /// given. Exports without a name of their own are for uploading.
    pub fn knows(self, path: &[&str]) -> bool {
        let Some((name, folders)) = path.split_last() else {
            return false;
        };
        let within = |app: &str| {
            folders
                .iter()
                .any(|folder| folder.eq_ignore_ascii_case(app))
        };
        let last = folders.last().copied().unwrap_or_default();
        match self {
            Self::Kuma => *name == "kuma.db",
            Self::Services => match *name {
                "services.yaml" => within("homepage") || matches!(folders, [] | ["config"]),
                "db.sqlite" => matches!(folders, [.., "appdata", "db"]),
                _ => false,
            },
            Self::Caddy => *name == "Caddyfile",
            Self::Stacks => matches!(
                *name,
                "compose.yml" | "compose.yaml" | "docker-compose.yml" | "docker-compose.yaml"
            ),
            Self::Alerts => {
                *name == "notifications.yml"
                    && (within("dozzle") || matches!(folders, [] | ["data"]))
            }
            Self::Homelable => *name == "homelab.db",
            Self::Beszel => *name == "data.db" && matches!(last, "beszel_data" | "beszel"),
        }
    }

    /// The biggest such file Bottleship can read.
    pub fn most(self, path: &str) -> u64 {
        match self {
            Self::Kuma | Self::Beszel => MAX_BYTES,
            Self::Services if is_database(path) => 64 * 1024 * 1024,
            Self::Services | Self::Alerts => 256 * 1024,
            Self::Homelable => 16 * 1024 * 1024,
            Self::Caddy => 1024 * 1024,
            Self::Stacks => crate::stacks::MAX_WRITE_BYTES as u64,
        }
    }
}

/// Whether a file is a SQLite database, by its name.
pub fn is_database(name: &str) -> bool {
    name.ends_with(".db") || name.ends_with(".sqlite")
}

/// Whether a name may be shown and looked into: whoever can write in the
/// folder picks these, and they end up on a page and in two logs. Hidden
/// files and folders are left alone.
pub fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.chars().any(|c| {
            c.is_control()
                || matches!(u32::from(c),
                    0x00AD | 0x061C | 0x180E | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB | 0xE0000..=0xE007F)
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    File,
    /// A database's newest changes (`-wal`), which belong to it.
    Log,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Look for the files this import knows.
    Look { list: List },
    /// Copy a found one, by its number.
    Copy { number: String },
    Page {
        copy: String,
        part: Part,
        offset: u64,
    },
    /// Drop the copy.
    End { copy: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub id: u64,
    pub at: i64,
    pub act: Act,
}

/// One file, to be shown and picked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub number: String,
    /// From the given folder on.
    pub path: String,
    pub size: u64,
    pub changed: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Done {
    /// `cut`: a limit was reached, so there may be more. `shut`: Ghostship
    /// may not look in some of the folders.
    Found {
        files: Vec<Found>,
        cut: bool,
        shut: bool,
    },
    Copied {
        copy: String,
        size: u64,
        log: Option<u64>,
    },
    Page {
        data: String,
        last: bool,
    },
    Ended,
    No {
        why: Why,
    },
}

/// Why not. Only these: a file's words never travel in an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Neither the word nor the folder.
    NotAllowed,
    /// Only the folder.
    NoWord,
    /// Only the word.
    NoFolder,
    /// The folder could be written to.
    Writable,
    /// [`ALLOWED_SECONDS`] are over.
    RanOut,
    /// This system has no way to open files that can't be led elsewhere.
    NoSafeWay,
    /// Another search or copy is under way, or one is stuck.
    Busy,
    Slow,
    TooMany,
    /// No such number (any more), or the file is another one now.
    Gone,
    NotReadable,
    TooBig,
    /// The app kept writing to it.
    Changing,
    /// Ghostship couldn't keep the copy.
    NoRoom,
    #[serde(other)]
    Other,
}

/// What's wrong with a request, if anything (checked at both ends).
pub fn problem(act: &Act) -> Option<&'static str> {
    match act {
        Act::Look { .. } => None,
        Act::Copy { number: name } | Act::Page { copy: name, .. } | Act::End { copy: name } => {
            (!move_ok(name)).then_some("that isn't a number Ghostship gave")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knows(list: List, path: &str) -> bool {
        list.knows(&path.split('/').collect::<Vec<_>>())
    }

    #[test]
    fn each_import_knows_its_own_files_and_no_others() {
        for (list, path) in [
            (List::Kuma, "uptime-kuma/data/kuma.db"),
            (List::Services, "homepage/config/services.yaml"),
            (List::Services, "config/services.yaml"),
            (List::Services, "homarr/appdata/db/db.sqlite"),
            (List::Caddy, "Caddyfile"),
            (List::Stacks, "stacks/media/compose.yaml"),
            (List::Alerts, "dozzle/data/notifications.yml"),
            (List::Homelable, "homelable/homelab.db"),
            (List::Beszel, "beszel/beszel_data/data.db"),
            (List::Beszel, "beszel/data.db"),
        ] {
            assert!(knows(list, path), "{path}");
            for other in List::ALL.into_iter().filter(|other| *other != list) {
                assert!(!knows(other, path), "{path} as {other:?}");
            }
        }
        for path in [
            "homeassistant/services.yaml",
            "other/notifications.yml",
            "other/data.db",
            "other/db.sqlite",
            "homarr/configs/default.json",
            "scanopy/export.json",
            "portainer/compose.tar.gz",
            "caddy/Caddyfile.old",
            "app/.env",
            "caddy/key.pem",
        ] {
            assert!(
                !List::ALL.into_iter().any(|list| knows(list, path)),
                "{path}"
            );
        }
        for list in List::ALL {
            assert_eq!(List::from_word(list.word()), Some(list));
        }
    }

    #[test]
    fn odd_and_hidden_names_are_left_alone() {
        for fine in ["compose.yaml", "Médias", "my stack"] {
            assert!(name_ok(fine), "{fine}");
        }
        for odd in [
            "",
            ".env",
            ".git",
            "a/b",
            "a\nb",
            "a\u{202e}b",
            "a\u{200b}b",
        ] {
            assert!(!name_ok(odd), "{odd:?}");
        }
    }

    #[test]
    fn a_request_has_a_number_never_a_path() {
        let number = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            problem(&Act::Copy {
                number: number.into()
            }),
            None
        );
        for wrong in ["", "../../etc/passwd", "stacks/compose.yaml"] {
            assert!(
                problem(&Act::Copy {
                    number: wrong.into()
                })
                .is_some()
            );
        }
        for more in [
            r#"{"look":{"list":"stacks","path":"/etc"}}"#,
            r#"{"copy":{"number":"0123456789abcdef0123456789abcdef","path":"/etc"}}"#,
            r#"{"look":{"list":"everything"}}"#,
        ] {
            assert!(serde_json::from_str::<Act>(more).is_err(), "{more}");
        }
        assert!(crate::HOST_ONLY_WORDS.contains(&WORD));
        assert_eq!(crate::ALLOW_WORDS.last(), Some(&WORD));
    }

    #[test]
    fn the_longest_list_fits_in_one_message() {
        // Every character of a path can take six as JSON writes it, but none
        // of those may be in a name; two is the most left (`\"`, `\\`).
        let files = (0..MAX_FOUND)
            .map(|_| Found {
                number: "f".repeat(32),
                path: "\"".repeat(MAX_PATHS / MAX_FOUND),
                size: u64::MAX,
                changed: i64::MIN,
            })
            .collect();
        let most = serde_json::to_string(&Done::Found {
            files,
            cut: true,
            shut: true,
        })
        .unwrap_or_default()
        .len();
        assert!(most > 0 && most + 200 < crate::MAX_MESSAGE, "{most}");
    }
}
