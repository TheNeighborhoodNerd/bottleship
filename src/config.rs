//! Start-up configuration, read from environment variables.
//!
//! Only what is needed before the database opens belongs here. Everything
//! else is a setting stored in the database and changed in the browser (f10).

use std::fmt;
use std::path::PathBuf;

use crate::caddy::{AdminAddress, CaddyPaths, is_plain_upstream};
use crate::net::{Network, NotANetwork};

/// Where Bottleship writes its Caddy snippet, unless `BOTTLESHIP_CADDY_DIR` says.
pub const DEFAULT_CADDY_DIR: &str = "/etc/caddy/bottleship";
/// Where Caddy writes the access log for GeoMetrikks, unless
/// `BOTTLESHIP_CADDY_ACCESS_LOG` says (a path inside Caddy's container).
pub const DEFAULT_CADDY_ACCESS_LOG: &str = "/var/log/caddy/bottleship-access.log";
/// The owner's Caddyfile, read only, unless `BOTTLESHIP_CADDYFILE` says.
pub const DEFAULT_CADDYFILE: &str = "/etc/caddy/Caddyfile";
/// Caddy's admin API, unless `BOTTLESHIP_CADDY_ADMIN` says. This is Caddy's own
/// default.
pub const DEFAULT_CADDY_ADMIN: &str = "http://localhost:2019";

/// Default port (f03): free in the IANA registry and unused by common lab apps.
pub const DEFAULT_PORT: u16 = 8585;
/// Default data folder inside the container. Mount a volume here.
pub const DEFAULT_DATA_DIR: &str = "/data";
/// Name of the single database file inside the data folder (f04).
pub const DATABASE_FILE: &str = "bottleship.db";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub data_dir: PathBuf,
    pub port: u16,
    /// Extra address ranges that count as "the home network", on top of the
    /// usual private ones. Needed when a home network hands out public IPv6
    /// addresses. From `BOTTLESHIP_HOME_NETWORKS`, separated by commas.
    pub home_networks: Vec<Network>,
    /// Where things are for "Connect to Caddy" (step 11).
    pub caddy: CaddyPaths,
    /// The folder Traefik's file provider watches, for Bottleship's one file
    /// there (`BOTTLESHIP_TRAEFIK_DIR`). Not set: Bottleship leaves Traefik alone.
    pub traefik_dir: Option<PathBuf>,
    /// Where scheduled backups go, from `BOTTLESHIP_BACKUP_DIR` (another disk, so
    /// a backup survives the data disk dying). `None`: `backups/` in the
    /// data folder.
    pub backup_dir: Option<PathBuf>,
    /// Where an online plugin library is, from `BOTTLESHIP_LIBRARY_URL`
    /// (step 32; an `https://` address). `None` unless it is set: plugins
    /// come with the image (#426), and the online library is deferred
    /// (image-only for now, 2026-12-04, #427).
    pub library_url: Option<String>,
    /// Another place to get themes from (0.0.6), from `BOTTLESHIP_THEMES_URL`
    /// (an `https://` address), and the key its list is signed with, from
    /// `BOTTLESHIP_THEMES_KEY`. `None`: Bottleship's own.
    pub themes_url: Option<String>,
    pub themes_key: Option<String>,
    /// `BOTTLESHIP_SECOND_STEP` (#412): `required` (the default) or
    /// `not-at-home`.
    pub second_step: crate::auth::SecondStepRule,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConfigError {
    InvalidPort(String),
    InvalidHomeNetwork(NotANetwork),
    InvalidCaddyAdmin(String),
    InvalidCaddyUpstream(String),
    InvalidCaddyDir(String),
    InvalidCaddyAccessLog(String),
    InvalidSecondStep(String),
    InvalidCaddyfileEdit(String),
    InvalidTraefikDir(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPort(value) => write!(
                f,
                "BOTTLESHIP_PORT is set to \"{value}\", which is not a port number. Use a number from 1 to 65535, for example {DEFAULT_PORT}."
            ),
            Self::InvalidSecondStep(value) => write!(
                f,
                "BOTTLESHIP_SECOND_STEP is set to \"{value}\". Use required (the default) or not-at-home."
            ),
            Self::InvalidCaddyfileEdit(value) => write!(
                f,
                "BOTTLESHIP_CADDYFILE_EDIT is set to \"{value}\". Use on (the default) or off."
            ),
            Self::InvalidHomeNetwork(problem) => {
                write!(f, "BOTTLESHIP_HOME_NETWORKS has a problem: {problem}")
            }
            Self::InvalidCaddyAdmin(value) => write!(
                f,
                "BOTTLESHIP_CADDY_ADMIN is set to \"{value}\". Use Caddy's admin address, like {DEFAULT_CADDY_ADMIN} or unix:/run/caddy/admin.sock."
            ),
            Self::InvalidCaddyUpstream(value) => write!(
                f,
                "BOTTLESHIP_CADDY_UPSTREAM is set to \"{value}\". Use the name and port Caddy reaches Bottleship at, like localhost:{DEFAULT_PORT} or bottleship:{DEFAULT_PORT}."
            ),
            Self::InvalidCaddyAccessLog(value) => write!(
                f,
                "BOTTLESHIP_CADDY_ACCESS_LOG is set to \"{value}\". Use a file under /var/log/ ending in .log, with only letters, digits, dots, dashes and underscores, like {DEFAULT_CADDY_ACCESS_LOG}."
            ),
            Self::InvalidTraefikDir(value) => write!(
                f,
                "BOTTLESHIP_TRAEFIK_DIR is set to \"{value}\". Use the full path of the folder Traefik's file provider watches, like /etc/traefik/dynamic."
            ),
            Self::InvalidCaddyDir(value) => write!(
                f,
                "BOTTLESHIP_CADDY_DIR is set to \"{value}\". Use a full folder path with no spaces, like {DEFAULT_CADDY_DIR}."
            ),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Reads `BOTTLESHIP_DATA_DIR`, `BOTTLESHIP_PORT` and `BOTTLESHIP_HOME_NETWORKS` from the
    /// environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Same as [`Config::from_env`], with the lookup passed in so tests don't
    /// have to change the real environment.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let data_dir = lookup("BOTTLESHIP_DATA_DIR")
            .filter(|value| !value.trim().is_empty())
            .map_or_else(|| PathBuf::from(DEFAULT_DATA_DIR), PathBuf::from);

        let port = match lookup("BOTTLESHIP_PORT").filter(|value| !value.trim().is_empty()) {
            None => DEFAULT_PORT,
            Some(value) => match value.trim().parse::<u16>() {
                Ok(port) if port != 0 => port,
                _ => return Err(ConfigError::InvalidPort(value)),
            },
        };

        let home_networks = lookup("BOTTLESHIP_HOME_NETWORKS")
            .unwrap_or_default()
            .split(',')
            .filter(|part| !part.trim().is_empty())
            .map(Network::parse)
            .collect::<Result<Vec<_>, _>>()
            .map_err(ConfigError::InvalidHomeNetwork)?;

        let set = |name: &str| lookup(name).filter(|value| !value.trim().is_empty());
        let folder = set("BOTTLESHIP_CADDY_DIR").unwrap_or_else(|| DEFAULT_CADDY_DIR.to_string());
        let folder = folder.trim().trim_end_matches('/').to_string();
        // The folder goes into the import line the owner copies, so it must
        // be a plain path Caddy reads the same way.
        if !folder.starts_with('/')
            || folder.len() < 2
            || folder.contains(|c: char| {
                c.is_whitespace() || c.is_control() || "\"'`{}#*?[]".contains(c)
            })
        {
            return Err(ConfigError::InvalidCaddyDir(folder));
        }
        let admin_text =
            set("BOTTLESHIP_CADDY_ADMIN").unwrap_or_else(|| DEFAULT_CADDY_ADMIN.to_string());
        let admin =
            AdminAddress::parse(&admin_text).ok_or(ConfigError::InvalidCaddyAdmin(admin_text))?;
        let upstream = set("BOTTLESHIP_CADDY_UPSTREAM")
            .map(|value| value.trim().to_string())
            .unwrap_or_else(|| format!("localhost:{port}"));
        if !is_plain_upstream(&upstream) {
            return Err(ConfigError::InvalidCaddyUpstream(upstream));
        }
        let access_log = set("BOTTLESHIP_CADDY_ACCESS_LOG").map_or_else(
            || DEFAULT_CADDY_ACCESS_LOG.to_string(),
            |value| value.trim().to_string(),
        );
        if !crate::caddy::access_log_path_ok(&access_log) {
            return Err(ConfigError::InvalidCaddyAccessLog(access_log));
        }
        let edit = match set("BOTTLESHIP_CADDYFILE_EDIT")
            .map(|value| value.trim().to_ascii_lowercase())
            .as_deref()
        {
            None | Some("on") => true,
            Some("off") => false,
            Some(other) => return Err(ConfigError::InvalidCaddyfileEdit(other.to_string())),
        };
        let caddy = CaddyPaths {
            folder: PathBuf::from(folder),
            caddyfile: set("BOTTLESHIP_CADDYFILE").map_or_else(
                || PathBuf::from(DEFAULT_CADDYFILE),
                |value| PathBuf::from(value.trim()),
            ),
            edit,
            admin,
            upstream,
            access_log,
        };

        let traefik_dir = match set("BOTTLESHIP_TRAEFIK_DIR").map(|value| value.trim().to_string())
        {
            Some(value) if !value.starts_with('/') || value.len() < 2 => {
                return Err(ConfigError::InvalidTraefikDir(value));
            }
            value => value.map(PathBuf::from),
        };

        let backup_dir = set("BOTTLESHIP_BACKUP_DIR").map(|value| PathBuf::from(value.trim()));
        let library_url = set("BOTTLESHIP_LIBRARY_URL").map(|value| value.trim().to_string());
        let themes_url = set("BOTTLESHIP_THEMES_URL").map(|value| value.trim().to_string());
        let themes_key = set("BOTTLESHIP_THEMES_KEY").map(|value| value.trim().to_string());

        let second_step = match set("BOTTLESHIP_SECOND_STEP") {
            None => crate::auth::SecondStepRule::Required,
            Some(value) => crate::auth::SecondStepRule::parse(&value)
                .ok_or(ConfigError::InvalidSecondStep(value))?,
        };

        Ok(Self {
            data_dir,
            port,
            home_networks,
            caddy,
            traefik_dir,
            backup_dir,
            library_url,
            themes_url,
            themes_key,
            second_step,
        })
    }

    /// Every default, with this data folder. For tests and tools.
    pub fn with_data_dir(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            port: DEFAULT_PORT,
            home_networks: Vec::new(),
            caddy: CaddyPaths::default(),
            traefik_dir: None,
            backup_dir: None,
            library_url: None,
            themes_url: None,
            themes_key: None,
            second_step: crate::auth::SecondStepRule::Required,
        }
    }

    pub fn database_path(&self) -> PathBuf {
        self.data_dir.join(DATABASE_FILE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        }
    }

    #[test]
    fn defaults_apply_when_nothing_is_set() {
        let config = Config::from_lookup(lookup(&[]));
        assert_eq!(
            config,
            Ok(Config {
                data_dir: PathBuf::from("/data"),
                port: 8585,
                home_networks: Vec::new(),
                caddy: CaddyPaths {
                    folder: PathBuf::from("/etc/caddy/bottleship"),
                    caddyfile: PathBuf::from("/etc/caddy/Caddyfile"),
                    edit: true,
                    admin: AdminAddress::Tcp {
                        host: "localhost".into(),
                        port: 2019
                    },
                    upstream: "localhost:8585".into(),
                    access_log: DEFAULT_CADDY_ACCESS_LOG.into(),
                },
                traefik_dir: None,
                backup_dir: None,
                library_url: None,
                themes_url: None,
                themes_key: None,
                second_step: crate::auth::SecondStepRule::Required,
            })
        );
    }

    #[test]
    fn values_from_the_environment_win() {
        let config = Config::from_lookup(lookup(&[
            ("BOTTLESHIP_DATA_DIR", "/srv/bottleship"),
            ("BOTTLESHIP_PORT", "9000"),
            ("BOTTLESHIP_BACKUP_DIR", "/mnt/usb/bottleship-backups"),
            ("BOTTLESHIP_LIBRARY_URL", "https://example.com/library"),
        ]));
        assert_eq!(
            config,
            Ok(Config {
                data_dir: PathBuf::from("/srv/bottleship"),
                port: 9000,
                home_networks: Vec::new(),
                caddy: CaddyPaths {
                    folder: PathBuf::from("/etc/caddy/bottleship"),
                    caddyfile: PathBuf::from("/etc/caddy/Caddyfile"),
                    edit: true,
                    admin: AdminAddress::Tcp {
                        host: "localhost".into(),
                        port: 2019
                    },
                    // Follows the port when not set.
                    upstream: "localhost:9000".into(),
                    access_log: DEFAULT_CADDY_ACCESS_LOG.into(),
                },
                traefik_dir: None,
                backup_dir: Some(PathBuf::from("/mnt/usb/bottleship-backups")),
                library_url: Some("https://example.com/library".to_string()),
                themes_url: None,
                themes_key: None,
                second_step: crate::auth::SecondStepRule::Required,
            })
        );
    }

    #[test]
    fn a_port_that_is_not_a_number_is_refused() {
        for bad in ["http", "0", "70000", "-1"] {
            let config = Config::from_lookup(lookup(&[("BOTTLESHIP_PORT", bad)]));
            assert_eq!(config, Err(ConfigError::InvalidPort(bad.to_string())));
        }
    }

    #[test]
    fn extra_home_networks_are_read_from_a_comma_separated_list() {
        let config = Config::from_lookup(lookup(&[(
            "BOTTLESHIP_HOME_NETWORKS",
            "2001:db8:aaaa::/48, 203.0.113.0/24,",
        )]));
        let networks = config.map(|config| config.home_networks);
        assert_eq!(
            networks,
            Ok(vec![
                Network::parse("2001:db8:aaaa::/48"),
                Network::parse("203.0.113.0/24"),
            ]
            .into_iter()
            .flatten()
            .collect())
        );
    }

    #[test]
    fn the_second_step_rule_is_read_and_anything_else_refused() {
        let rule = |value: &str| {
            Config::from_lookup(lookup(&[("BOTTLESHIP_SECOND_STEP", value)]))
                .map(|config| config.second_step)
        };
        assert_eq!(
            rule("not-at-home"),
            Ok(crate::auth::SecondStepRule::NotAtHome)
        );
        assert_eq!(rule("required"), Ok(crate::auth::SecondStepRule::Required));
        assert_eq!(rule(" "), Ok(crate::auth::SecondStepRule::Required));
        // A typo stops Bottleship rather than quietly doing either.
        assert_eq!(
            rule("off"),
            Err(ConfigError::InvalidSecondStep("off".into()))
        );
    }

    #[test]
    fn a_home_network_that_is_not_a_range_is_refused() {
        let config = Config::from_lookup(lookup(&[("BOTTLESHIP_HOME_NETWORKS", "my house")]));
        assert!(matches!(config, Err(ConfigError::InvalidHomeNetwork(_))));
    }

    #[test]
    fn caddy_settings_are_read_and_checked() {
        let config = Config::from_lookup(lookup(&[
            ("BOTTLESHIP_CADDY_DIR", "/caddy/bottleship/"),
            ("BOTTLESHIP_CADDYFILE", "/caddy/Caddyfile"),
            ("BOTTLESHIP_CADDY_ADMIN", "unix:/run/caddy/admin.sock"),
            ("BOTTLESHIP_CADDY_UPSTREAM", "bottleship:8585"),
        ]))
        .map(|config| config.caddy);
        assert_eq!(
            config,
            Ok(CaddyPaths {
                folder: PathBuf::from("/caddy/bottleship"),
                caddyfile: PathBuf::from("/caddy/Caddyfile"),
                edit: true,
                admin: AdminAddress::Unix("/run/caddy/admin.sock".into()),
                upstream: "bottleship:8585".into(),
                access_log: DEFAULT_CADDY_ACCESS_LOG.into(),
            })
        );
        let edit = |value: &'static str| {
            Config::from_lookup(lookup(&[("BOTTLESHIP_CADDYFILE_EDIT", value)]))
                .map(|config| config.caddy.edit)
        };
        assert_eq!(edit("off"), Ok(false));
        assert_eq!(edit(" On "), Ok(true));
        assert!(edit("maybe").is_err());
        for (name, bad) in [
            ("BOTTLESHIP_CADDY_DIR", "caddy/bottleship"),
            ("BOTTLESHIP_CADDY_DIR", "/etc/caddy/my bottleship"),
            ("BOTTLESHIP_CADDY_DIR", "/"),
            ("BOTTLESHIP_CADDY_ADMIN", "localhost:2019"),
            ("BOTTLESHIP_CADDY_UPSTREAM", "bottleship"),
            ("BOTTLESHIP_CADDY_UPSTREAM", "bottleship:8585 {"),
            ("BOTTLESHIP_CADDY_ACCESS_LOG", "/etc/passwd"),
            ("BOTTLESHIP_CADDY_ACCESS_LOG", "/var/log/../etc/x.log"),
            ("BOTTLESHIP_CADDY_ACCESS_LOG", "/var/log/caddy/a b.log"),
            ("BOTTLESHIP_CADDY_ACCESS_LOG", "/var/log/caddy/x.txt"),
            ("BOTTLESHIP_CADDY_ACCESS_LOG", "/var/log/caddy/x.log}"),
            ("BOTTLESHIP_CADDY_ACCESS_LOG", "/var/log//x.log"),
        ] {
            assert!(
                Config::from_lookup(lookup(&[(name, bad)])).is_err(),
                "{name}={bad}"
            );
        }
    }

    #[test]
    fn the_database_is_one_file_in_the_data_folder() {
        let config = Config::from_lookup(lookup(&[]));
        assert_eq!(
            config.map(|config| config.database_path()),
            Ok(PathBuf::from("/data/bottleship.db"))
        );
    }
}
