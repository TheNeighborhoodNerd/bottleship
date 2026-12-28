//! Copying one known file out of a known app's container, so Bottleship can
//! import it (2026-12-17: the file is on the server, not on the laptop).
//! Needs [`WORD`], which only the host's own `GHOSTSHIP_ALLOW` can give:
//! such a file can hold the app's passwords.
//!
//! Bottleship names an app and a part, never a path: the apps, the images
//! they are known by and the one file of each are the list here, checked on
//! the host. The app is only read, never stopped or changed. The copy waits
//! in Ghostship's own folder, is read in pages, and is removed at the end
//! (or once nothing was read for [`IDLE_SECONDS`]).

use serde::{Deserialize, Serialize};

use crate::images::move_ok;
use crate::protected::image_name;

pub const WORD: &str = "app_files";
pub const FEATURE_APP_FILES: &str = "app_files";
/// The biggest copy: a status history can be hundreds of megabytes.
pub const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// A copy nothing is read from for this long is dropped. Bottleship waits
/// far shorter for any one page, so an import still going never gets there.
pub const IDLE_SECONDS: u64 = 2 * 60;

/// An app whose own file Bottleship can import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum App {
    UptimeKuma,
    Homarr,
    Homepage,
    Portainer,
    Dozzle,
    Caddy,
    Homelable,
    Beszel,
}

impl App {
    pub const ALL: [Self; 8] = [
        Self::UptimeKuma,
        Self::Homarr,
        Self::Homepage,
        Self::Portainer,
        Self::Dozzle,
        Self::Caddy,
        Self::Homelable,
        Self::Beszel,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Self::UptimeKuma => "uptime_kuma",
            Self::Homarr => "homarr",
            Self::Homepage => "homepage",
            Self::Portainer => "portainer",
            Self::Dozzle => "dozzle",
            Self::Caddy => "caddy",
            Self::Homelable => "homelable",
            Self::Beszel => "beszel",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|app| app.word() == word)
    }

    /// The last part of its image's name, as its makers publish it.
    fn images(self) -> &'static [&'static str] {
        match self {
            Self::UptimeKuma => &["uptime-kuma"],
            Self::Homarr => &["homarr"],
            Self::Homepage => &["homepage"],
            Self::Portainer => &["portainer", "portainer-ce", "portainer-ee"],
            Self::Dozzle => &["dozzle"],
            Self::Caddy => &["caddy"],
            // The half that keeps the data; the web page is its own image.
            Self::Homelable => &["homelable-backend"],
            // The hub; its agents (`beszel-agent`) keep nothing.
            Self::Beszel => &["beszel"],
        }
    }

    /// The app an image runs.
    pub fn of_image(image: &str) -> Option<Self> {
        let name = image_name(image).to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|app| app.images().contains(&name.as_str()))
    }

    /// Where the file is in the app's container; for Portainer, the folder
    /// of its stacks.
    fn path(self) -> &'static str {
        match self {
            Self::UptimeKuma => "/app/data/kuma.db",
            Self::Homarr => "/appdata/db/db.sqlite",
            Self::Homepage => "/app/config/services.yaml",
            Self::Portainer => "/data/compose",
            Self::Dozzle => "/data/notifications.yml",
            Self::Caddy => "/etc/caddy/Caddyfile",
            Self::Homelable => "/app/data/homelab.db",
            // Looked up in the official image (0.21.2, 2026-12-23).
            Self::Beszel => "/beszel_data/data.db",
        }
    }

    /// Its file is a SQLite database, which may have a [`Part::Log`].
    pub fn is_database(self) -> bool {
        matches!(
            self,
            Self::UptimeKuma | Self::Homarr | Self::Homelable | Self::Beszel
        )
    }

    /// Where `part` is, if this app has one.
    pub fn place(self, part: Part) -> Option<String> {
        match part {
            Part::File => Some(self.path().to_string()),
            Part::Log => self.is_database().then(|| [self.path(), "-wal"].concat()),
        }
    }
}

const TOO_BIG: &str = " is too big to copy";

/// A host's refusal of a file over [`MAX_BYTES`], with its size.
pub fn too_big(file: &str, size: u64) -> String {
    format!("{file}{TOO_BIG} ({size} bytes)")
}

/// Whether a refusal is [`too_big`], and the size if it says so: a Ghostship
/// before 0.0.7 doesn't.
pub fn said_too_big(why: &str) -> Option<Option<u64>> {
    let (_, rest) = why.rsplit_once(TOO_BIG)?;
    let size = rest
        .trim()
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(" bytes)"));
    Some(size.and_then(|size| size.parse().ok()))
}

/// Whether the database copied between these two logs goes with the second:
/// both are of the same round (the salts, bytes 16 to 24 of a log's header).
pub fn same_round(before: Option<&[u8]>, after: Option<&[u8]>) -> bool {
    match (before, after) {
        // Nothing waiting, or the first changes of a new round: the
        // database was still.
        (None, _) => true,
        // Written into the database in between.
        (Some(_), None) => false,
        (Some(before), Some(after)) => before.get(16..24) == after.get(16..24),
    }
}

/// Which file of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    File,
    /// A database's newest changes, which it keeps beside itself while the
    /// app runs (`-wal`).
    Log,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AppFilesAct {
    /// Copy it, as a tar file. `copy`: Bottleship's name for this copy
    /// ([`move_ok`]).
    Start {
        container: String,
        app: App,
        part: Part,
        copy: String,
    },
    Page {
        copy: String,
        offset: u64,
    },
    /// Drop the copy.
    End {
        copy: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppFilesRequest {
    pub id: u64,
    pub at: i64,
    pub act: AppFilesAct,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppFilesDone {
    /// The copy is ready; its size.
    Ready {
        size: u64,
    },
    /// The container has no such file.
    Missing,
    Page {
        data: String,
        last: bool,
    },
}

/// What's wrong with the request, if anything (checked at both ends).
pub fn problem(act: &AppFilesAct) -> Option<&'static str> {
    match act {
        AppFilesAct::Start {
            container,
            app,
            part,
            copy,
        } => {
            if !crate::terminal::container_ok(container) {
                Some("that isn't a container's name")
            } else if app.place(*part).is_none() {
                Some("that app has no such file")
            } else {
                (!move_ok(copy)).then_some("that isn't a copy's name")
            }
        }
        AppFilesAct::Page { copy, .. } | AppFilesAct::End { copy } => {
            (!move_ok(copy)).then_some("that isn't a copy's name")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_are_known_by_their_image_and_nothing_else() {
        for (image, app) in [
            ("docker.io/louislam/uptime-kuma:2", Some(App::UptimeKuma)),
            ("ghcr.io/homarr-labs/homarr@sha256:00", Some(App::Homarr)),
            ("portainer/portainer-ce:lts", Some(App::Portainer)),
            ("caddy", Some(App::Caddy)),
            ("ghcr.io/gethomepage/homepage:latest", Some(App::Homepage)),
            ("amir20/dozzle", Some(App::Dozzle)),
            ("docker.io/henrygd/beszel:latest", Some(App::Beszel)),
            ("henrygd/beszel-agent", None),
            ("vaultwarden/server", None),
            ("me/not-uptime-kuma", None),
            ("bottleship", None),
        ] {
            assert_eq!(App::of_image(image), app, "{image}");
        }
        for app in App::ALL {
            assert_eq!(App::from_word(app.word()), Some(app));
        }
    }

    #[test]
    fn a_request_names_an_app_never_a_path() {
        let start = |container: &str, app, part, copy: &str| AppFilesAct::Start {
            container: container.into(),
            app,
            part,
            copy: copy.into(),
        };
        let copy = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            problem(&start("kuma", App::UptimeKuma, Part::Log, copy)),
            None
        );
        for wrong in [
            start("../kuma", App::UptimeKuma, Part::File, copy),
            start("dozzle", App::Dozzle, Part::Log, copy),
            start("kuma", App::UptimeKuma, Part::File, "../../etc/passwd"),
            AppFilesAct::End { copy: "x".into() },
        ] {
            assert!(problem(&wrong).is_some(), "{wrong:?}");
        }
        assert!(
            serde_json::from_str::<AppFilesAct>(
                r#"{"start":{"container":"a","app":"caddy","part":"file","copy":"b","path":"/etc"}}"#
            )
            .is_err()
        );
    }

    #[test]
    fn a_refusal_for_size_is_known_with_or_without_the_size() {
        assert_eq!(said_too_big(&too_big("kuma's file", 9)), Some(Some(9)));
        assert_eq!(said_too_big("kuma's file is too big to copy"), Some(None));
        assert_eq!(said_too_big("the engine didn't answer"), None);
    }
}
