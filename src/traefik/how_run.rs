//! How a Traefik container was started, for the setup script: which folder
//! its file provider reads and where that is on the machine, whether its API
//! answers, and which networks it is on. Read from what Podman or Docker say
//! about the container, and from Traefik's settings file when it has one.
//! Nothing here asks Traefik or changes anything.

use std::collections::BTreeMap;

use serde_json::Value;
use yaml_rust2::{Yaml, YamlLoader};

/// The kinds of settings file, in the order Traefik tries them.
const KINDS: [&str; 3] = [".toml", ".yaml", ".yml"];
/// Networks without names for the containers on them, so nothing to join.
const NAMELESS: [&str; 7] = [
    "bridge",
    "host",
    "none",
    "podman",
    "pasta",
    "slirp4netns",
    "",
];

#[derive(Debug, PartialEq, Eq)]
pub enum Folder {
    /// On the machine.
    At(String),
    /// The file provider reads no folder.
    Unset,
    /// Only inside the container.
    NotShared(String),
    /// In a volume, or with characters that don't fit in the script's lines.
    Unusual(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ApiDoor {
    /// `api.insecure`: at this port, without a password.
    Open(u16),
    /// On, but only through a router of the owner's.
    Routed,
    Off,
}

#[derive(Debug, PartialEq, Eq)]
pub struct HowRun {
    pub folder: Folder,
    pub api: ApiDoor,
    pub networks: Vec<String>,
}

/// Traefik's own entry point, for an API that isn't on yet. Traefik keeps
/// routers that don't name it away from it (3.3.7 and 3.8.3).
#[derive(Debug, PartialEq, Eq)]
pub struct ApiPlace {
    pub port: u16,
    /// It needs its address set too.
    pub unset: bool,
}

/// Why start settings can't be put before the ones Traefik has.
#[derive(Debug, PartialEq, Eq)]
pub enum NoRoom {
    File,
    NoArguments,
    Command,
    User,
    Certificates,
    ApiOff,
    ApiPublished,
    OneFile,
}

impl NoRoom {
    pub fn why(&self) -> &'static str {
        match self {
            Self::File => "it has a settings file, and takes no start settings beside it",
            Self::NoArguments => "it was started without arguments",
            Self::Command => "it was started with a command of its own",
            Self::User => "it doesn't run as root in its container",
            Self::Certificates => {
                "it keeps its certificates only inside its container, so a new one would lose them"
            }
            Self::ApiOff => "its API was turned off on purpose",
            Self::ApiPublished => "the port its API would get can be reached from outside",
            Self::OneFile => "it was told to read one settings file",
        }
    }
}

/// One container, as `inspect` tells it.
pub struct Inspected(Value);

/// Traefik's start settings, by lower-case name. It takes one source only: a
/// file, else its arguments, else the environment.
type Settings = BTreeMap<String, String>;

impl Inspected {
    pub fn read(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        value.get("Config")?.as_object()?;
        Some(Self(value))
    }

    fn words(&self, name: &str) -> Vec<&str> {
        match &self.0["Config"][name] {
            Value::Array(all) => all.iter().filter_map(Value::as_str).collect(),
            // Podman 4 says the entry point as one text.
            Value::String(one) => one.split_whitespace().collect(),
            _ => Vec::new(),
        }
    }

    fn arguments(&self) -> Settings {
        let words = [self.words("Entrypoint"), self.words("Cmd")].concat();
        let mut found = Settings::new();
        let mut words = words.into_iter().peekable();
        while let Some(word) = words.next() {
            let Some(name) = word.strip_prefix("--") else {
                continue;
            };
            let (name, value) = match name.split_once('=') {
                Some((name, value)) => (name, value.to_string()),
                None => match words.next_if(|next| !next.starts_with('-')) {
                    Some(value) => (name, value.to_string()),
                    None => (name, "true".to_string()),
                },
            };
            found.insert(name.to_ascii_lowercase(), value);
        }
        found
    }

    fn environment(&self) -> Settings {
        self.words("Env")
            .into_iter()
            .filter_map(|line| line.split_once('='))
            .filter_map(|(name, value)| {
                let name = name.strip_prefix("TRAEFIK_")?;
                let name = name.to_ascii_lowercase().replace('_', ".");
                Some((name, value.to_string()))
            })
            .collect()
    }

    /// Where a path of the container is on the machine.
    fn on_the_machine(&self, inside: &str) -> Folder {
        let inside = inside.trim_end_matches('/');
        let mounts = self.0["Mounts"].as_array().into_iter().flatten();
        let mount = mounts
            .filter_map(|mount| {
                let at = mount["Destination"].as_str()?.trim_end_matches('/');
                let rest = inside.strip_prefix(at)?;
                (rest.is_empty() || rest.starts_with('/')).then_some((at.len(), rest, mount))
            })
            .max_by_key(|(length, ..)| *length);
        let Some((_, rest, mount)) = mount else {
            return Folder::NotShared(inside.to_string());
        };
        let source = mount["Source"].as_str().unwrap_or_default();
        let path = [source.trim_end_matches('/'), rest].concat();
        // It goes into a line of a file as it is.
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"/._-".contains(&byte);
        let usual = mount["Type"].as_str() == Some("bind")
            && path.len() > 1
            && path.starts_with('/')
            && path.bytes().all(plain)
            && !path.split('/').any(|part| part == "..");
        if usual {
            Folder::At(path)
        } else {
            Folder::Unusual(inside.to_string())
        }
    }

    /// The settings files to look for in the container, in Traefik's order
    /// (tried on 3.3.7 and 3.8.3). The first that is there is the only source
    /// it takes, whatever its arguments say.
    pub fn settings_files(&self) -> Vec<String> {
        let environment = self.environment();
        let arguments = self.arguments();
        let named = arguments
            .get("configfile")
            .or_else(|| environment.get("configfile"));
        if let Some(one) = named {
            return vec![one.clone()];
        }
        let set = |name: &str| {
            self.words("Env")
                .into_iter()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        };
        let home = set("HOME").unwrap_or("/root");
        // Unset, it leaves "/traefik".
        let config = set("XDG_CONFIG_HOME").unwrap_or_default();
        let from = self.0["Config"]["WorkingDir"].as_str().unwrap_or_default();
        [
            "/etc/traefik/traefik".to_string(),
            [config, "/traefik"].concat(),
            [home, "/.config/traefik"].concat(),
            // Another user has no home there.
            "/.config/traefik".to_string(),
            [from.trim_end_matches('/'), "/traefik"].concat(),
        ]
        .iter()
        .flat_map(|path| KINDS.map(|kind| [path, kind].concat()))
        .collect()
    }

    /// `file`: Traefik's settings file, when it has one. `None` when that
    /// can't be read.
    pub fn how_run(&self, file: Option<&str>) -> Option<HowRun> {
        let settings = match file {
            Some(text) => from_yaml(text)?,
            None => {
                let arguments = self.arguments();
                if arguments.keys().any(|name| name != "configfile") {
                    arguments
                } else {
                    self.environment()
                }
            }
        };
        let folder = match settings.get("providers.file.directory") {
            Some(inside) if inside.starts_with('/') => self.on_the_machine(inside),
            Some(inside) if !inside.is_empty() => Folder::Unusual(inside.clone()),
            _ => Folder::Unset,
        };
        let networks = self.0["NetworkSettings"]["Networks"]
            .as_object()
            .into_iter()
            .flat_map(|networks| networks.keys())
            .filter(|name| !NAMELESS.contains(&name.as_str()))
            .cloned()
            .collect();
        Some(HowRun {
            folder,
            api: api_door(&settings),
            networks,
        })
    }
}

impl Inspected {
    /// Whether the script may put start settings before Traefik's arguments,
    /// and where the API goes when it is off.
    pub fn room(&self, file: Option<&str>) -> Result<Option<ApiPlace>, NoRoom> {
        if file.is_some() {
            return Err(NoRoom::File);
        }
        let settings = self.arguments();
        if settings.keys().all(|name| name == "configfile") {
            return Err(NoRoom::NoArguments);
        }
        // The image's own start script puts "traefik" before arguments.
        let flags_only = self
            .words("Cmd")
            .first()
            .is_some_and(|word| word.starts_with('-'));
        if self.words("Entrypoint") != ["/entrypoint.sh"] || !flags_only {
            return Err(NoRoom::Command);
        }
        let user = self.0["Config"]["User"].as_str().unwrap_or_default();
        if !matches!(user, "" | "0" | "root" | "0:0" | "root:root") {
            return Err(NoRoom::User);
        }
        if !self.keeps_certificates(&settings) {
            return Err(NoRoom::Certificates);
        }
        let any = |start: &str| settings.keys().any(|name| name.starts_with(start));
        if any("providers.file") && !settings.contains_key("providers.file.directory") {
            return Err(NoRoom::OneFile);
        }
        if api_door(&settings) != ApiDoor::Off {
            return Ok(None);
        }
        if settings.contains_key("api") {
            return Err(NoRoom::ApiOff);
        }
        self.api_place(&settings).map(Some)
    }

    fn api_place(&self, settings: &Settings) -> Result<ApiPlace, NoRoom> {
        let port_of = |address: &str| {
            let port = address.trim_end_matches("/tcp").rsplit_once(':')?.1;
            port.parse::<u16>().ok()
        };
        let published = |port: u16| {
            let ports = &self.0["NetworkSettings"]["Ports"];
            ports[[port.to_string().as_str(), "/tcp"].concat()]
                .as_array()
                .is_some_and(|to| !to.is_empty())
        };
        let set = settings.get("entrypoints.traefik.address");
        // These use it too, at its usual port.
        let in_use = ["ping", "metrics", "providers.rest"].iter().any(|what| {
            settings.keys().any(|name| {
                name.strip_prefix(what)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            })
        });
        let port = match set {
            Some(address) => port_of(address).ok_or(NoRoom::ApiPublished)?,
            None if in_use => 8080,
            None => {
                let taken: Vec<u16> = settings
                    .iter()
                    .filter(|(name, _)| {
                        name.starts_with("entrypoints.") && name.ends_with(".address")
                    })
                    .filter_map(|(_, address)| port_of(address))
                    .collect();
                (8099..8199)
                    .find(|port| !taken.contains(port) && !published(*port))
                    .ok_or(NoRoom::ApiPublished)?
            }
        };
        if published(port) {
            return Err(NoRoom::ApiPublished);
        }
        Ok(ApiPlace {
            port,
            unset: set.is_none(),
        })
    }

    /// A container with other start settings is a new one: what the old one
    /// kept only in itself is gone.
    fn keeps_certificates(&self, settings: &Settings) -> bool {
        let mounted = |path: &str| {
            let mounts = self.0["Mounts"].as_array().into_iter().flatten();
            mounts
                .filter(|mount| mount["Type"].as_str() != Some("tmpfs"))
                .filter_map(|mount| mount["Destination"].as_str())
                .map(|at| at.trim_end_matches('/'))
                .any(|at| {
                    path.strip_prefix(at)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                })
        };
        settings
            .keys()
            .filter_map(|name| {
                let name = name.strip_prefix("certificatesresolvers.")?;
                name.split_once(".acme").map(|(resolver, _)| resolver)
            })
            .all(|resolver| {
                let name = ["certificatesresolvers.", resolver, ".acme.storage"].concat();
                let path = settings.get(&name).map_or("acme.json", String::as_str);
                let path = path.strip_prefix("./").unwrap_or(path);
                if path.starts_with('/') {
                    mounted(path)
                } else {
                    // The image starts in /.
                    let home = self.0["Config"]["WorkingDir"].as_str().unwrap_or_default();
                    mounted(&[home.trim_end_matches('/'), "/", path].concat())
                }
            })
    }
}

fn yes(value: &str) -> bool {
    value.eq_ignore_ascii_case("true") || value == "1"
}

fn api_door(settings: &Settings) -> ApiDoor {
    let is = |name: &str| settings.get(name).is_some_and(|value| yes(value));
    if is("api.insecure") {
        let address = settings.get("entrypoints.traefik.address");
        let address = address.map_or(":8080", String::as_str);
        let address = address.trim_end_matches("/tcp");
        return match address.rsplit_once(':') {
            // On one address of its own only, so maybe not for Bottleship.
            Some((host, _)) if !matches!(host, "" | "0.0.0.0" | "[::]") => ApiDoor::Routed,
            Some((_, port)) => port.parse().map_or(ApiDoor::Off, ApiDoor::Open),
            None => ApiDoor::Off,
        };
    }
    let any = settings
        .iter()
        .any(|(name, value)| (name == "api" && yes(value)) || name.starts_with("api."));
    if any { ApiDoor::Routed } else { ApiDoor::Off }
}

fn from_yaml(text: &str) -> Option<Settings> {
    fn walk(name: &str, value: &Yaml, found: &mut Settings) {
        let text = match value {
            Yaml::Hash(map) => {
                for (key, value) in map {
                    let Some(key) = key.as_str() else { continue };
                    let key = key.to_ascii_lowercase();
                    let name = if name.is_empty() {
                        key
                    } else {
                        [name, ".", &key].concat()
                    };
                    walk(&name, value, found);
                }
                // `api: {}` turns it on.
                if !map.is_empty() || name.is_empty() {
                    return;
                }
                "true".to_string()
            }
            Yaml::Boolean(yes) => yes.to_string(),
            Yaml::Integer(number) => number.to_string(),
            Yaml::String(text) => text.clone(),
            _ => return,
        };
        found.insert(name.to_string(), text);
    }
    let all = YamlLoader::load_from_str(text).ok()?;
    let mut found = Settings::new();
    match all.first() {
        None => {}
        Some(all @ Yaml::Hash(_)) => walk("", all, &mut found),
        // TOML reads as one text.
        Some(_) => return None,
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use serde_json::json;

    use super::*;

    fn with(command: &[&str], env: &[&str]) -> Inspected {
        let container = json!({
            "Config": {"Entrypoint": ["/entrypoint.sh"], "Cmd": command, "Env": env},
            "Mounts": [
                {"Type": "bind", "Source": "/srv/traefik", "Destination": "/etc/traefik"},
                {"Type": "bind", "Source": "/srv/own", "Destination": "/etc/traefik/own/"},
                {"Type": "volume", "Name": "v", "Source": "/var/lib/v/_data", "Destination": "/vol"},
            ],
            "NetworkSettings": {"Networks": {"bridge": {}, "proxy": {}}},
        });
        Inspected::read(&container.to_string()).unwrap()
    }

    #[test]
    fn its_arguments_say_the_folder_and_the_api() {
        let traefik = with(
            &[
                "traefik",
                "--api.insecure",
                "--providers.file.watch=true",
                "--Providers.File.Directory=/etc/traefik/dynamic/",
            ],
            &["CF_DNS_API_TOKEN=x"],
        );
        let how = traefik.how_run(None).unwrap();
        assert_eq!(how.folder, Folder::At("/srv/traefik/dynamic".into()));
        assert_eq!(how.api, ApiDoor::Open(8080));
        assert_eq!(how.networks, ["proxy"]);
    }

    #[test]
    fn its_settings_file_is_looked_for_where_traefik_looks() {
        let files = with(&["--ping"], &["XDG_CONFIG_HOME=/xdg"]).settings_files();
        assert_eq!(
            files[..4],
            [
                "/etc/traefik/traefik.toml",
                "/etc/traefik/traefik.yaml",
                "/etc/traefik/traefik.yml",
                "/xdg/traefik.toml",
            ]
        );
        assert!(files.contains(&"/root/.config/traefik.yml".to_string()));
        assert_eq!(files.last().unwrap(), "/traefik.yml");
        // Told where, it looks nowhere else.
        let named = with(&["--configFile=/vol/mine.yml"], &[]);
        assert_eq!(named.settings_files(), ["/vol/mine.yml"]);
    }

    #[test]
    fn a_settings_file_is_the_only_source() {
        let traefik = with(&["--api.insecure=true"], &[]);
        let file =
            "api:\n  dashboard: true\nproviders:\n  file:\n    directory: /etc/traefik/own\n";
        let how = traefik.how_run(Some(file)).unwrap();
        assert_eq!(how.folder, Folder::At("/srv/own".into()));
        assert_eq!(how.api, ApiDoor::Routed);
        assert_eq!(
            traefik.how_run(Some("api: {}\n")).unwrap().api,
            ApiDoor::Routed
        );
        assert_eq!(traefik.how_run(Some("[api]\ninsecure = true\n")), None);
    }

    #[test]
    fn the_environment_counts_without_arguments() {
        let env = &[
            "TRAEFIK_PROVIDERS_FILE_DIRECTORY=/vol/d",
            "TRAEFIK_API_INSECURE=true",
            "TRAEFIK_ENTRYPOINTS_TRAEFIK_ADDRESS=:9000",
        ];
        let how = with(&[], env).how_run(None).unwrap();
        assert_eq!(how.folder, Folder::Unusual("/vol/d".into()));
        assert_eq!(how.api, ApiDoor::Open(9000));
        let how = with(&["--log.level=INFO"], env).how_run(None).unwrap();
        assert_eq!(how.folder, Folder::Unset);
        assert_eq!(how.api, ApiDoor::Off);
    }

    #[test]
    fn what_the_script_could_not_write_down_is_not_guessed() {
        let own = |folder: &str| {
            let argument = ["--providers.file.directory=", folder].concat();
            with(&[&argument], &[]).how_run(None).unwrap().folder
        };
        assert_eq!(own("/inside"), Folder::NotShared("/inside".into()));
        assert_eq!(
            own("/etc/traefikish"),
            Folder::NotShared("/etc/traefikish".into())
        );
        for odd in [
            "/etc/traefik/my own",
            "/etc/traefik/a:b",
            "/etc/traefik/../x",
        ] {
            assert_eq!(own(odd), Folder::Unusual(odd.into()));
        }
    }

    #[test]
    fn an_api_on_one_address_only_is_not_open_to_bottleship() {
        let command = [
            "--api.insecure=true",
            "--entrypoints.traefik.address=127.0.0.1:8080",
        ];
        let how = with(&command, &[]).how_run(None).unwrap();
        assert_eq!(how.api, ApiDoor::Routed);
    }

    #[test]
    fn start_settings_fit_only_before_plain_arguments() {
        let room = |command: &[&str]| with(command, &[]).room(None);
        let at = |port, unset| Ok(Some(ApiPlace { port, unset }));
        assert_eq!(room(&["--providers.docker=true"]), at(8099, true));
        assert_eq!(
            room(&["--entrypoints.odd.address=:8099", "--ping=true"]),
            at(8080, true)
        );
        assert_eq!(room(&["--entrypoints.odd.address=:8099"]), at(8100, true));
        assert_eq!(
            room(&["--entrypoints.traefik.address=:9000/tcp"]),
            at(9000, false)
        );
        assert_eq!(room(&["--api.insecure=true"]), Ok(None));

        assert_eq!(room(&[]), Err(NoRoom::NoArguments));
        assert_eq!(room(&["traefik", "--ping"]), Err(NoRoom::Command));
        assert_eq!(room(&["--api=false"]), Err(NoRoom::ApiOff));
        assert_eq!(
            room(&["--providers.file.filename=/etc/traefik/one.yml"]),
            Err(NoRoom::OneFile)
        );
        assert_eq!(
            with(&["--ping"], &[]).room(Some("api: {}\n")),
            Err(NoRoom::File)
        );
    }

    #[test]
    fn a_new_container_must_not_lose_certificates() {
        let room = |storage: &str| {
            let storage = ["--certificatesresolvers.le.acme.storage=", storage].concat();
            with(
                &[
                    "--certificatesresolvers.le.acme.email=a@example.com",
                    &storage,
                ],
                &[],
            )
            .room(None)
        };
        assert!(room("/etc/traefik/acme.json").is_ok());
        assert!(room("/vol/acme.json").is_ok());
        assert_eq!(room("/acme.json"), Err(NoRoom::Certificates));
        assert_eq!(room("acme.json"), Err(NoRoom::Certificates));
        // Traefik's own choice is acme.json too.
        let unsaid = with(&["--certificatesresolvers.le.acme.tlschallenge=true"], &[]);
        assert_eq!(unsaid.room(None), Err(NoRoom::Certificates));
    }

    #[test]
    fn a_published_port_is_no_place_for_the_api() {
        let mut traefik = with(&["--ping=true"], &[]);
        traefik.0["NetworkSettings"]["Ports"] = json!({"8080/tcp": [{"HostPort": "8080"}]});
        assert_eq!(traefik.room(None), Err(NoRoom::ApiPublished));
        traefik.0["NetworkSettings"]["Ports"] = json!({"8080/tcp": null});
        assert!(traefik.room(None).is_ok());
        traefik.0["Config"]["User"] = json!("1000");
        assert_eq!(traefik.room(None), Err(NoRoom::User));
    }
}
