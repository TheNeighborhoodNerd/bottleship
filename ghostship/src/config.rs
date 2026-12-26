//! Ghostship's settings, from its environment, and what it keeps in `/data`.

use std::path::{Path, PathBuf};

/// RFC 4648 base32, as authenticator apps read it (the shared coder).
pub use ghostship_proto::totp::base32_encode as base32;
use ghostship_proto::{KEY_LEN, Keypair};
use serde::{Deserialize, Serialize};

/// What the host may let Ghostship do (`GHOSTSHIP_ALLOW`): readings (44a),
/// starting, stopping and restarting containers (44b), and (step 44, network
/// map) reading the network's devices and sweeping one subnet for them,
/// (step 50) reading Suricata's alerts, (step 51c) watching itself, and
/// (step 52) checking which devices answer and waking one, and (step 49d)
/// reading graphics cards, (step 49d-2) the state of named system services
/// (`units`) and starting, stopping or restarting them (`unit_control`).
pub use ghostship_proto::ALLOW_WORDS as KNOWN;

/// Words this machine's own code turns on and off, never a passkey (see
/// [`ghostship_proto::CODE_ONLY_WORDS`]).
pub use ghostship_proto::CODE_ONLY_WORDS as CODE_ONLY;
/// Allow words only the host's own `GHOSTSHIP_ALLOW` can give (see
/// [`ghostship_proto::HOST_ONLY_WORDS`]).
pub use ghostship_proto::HOST_ONLY_WORDS as HOST_ONLY;
/// How long a right authenticator code (or `ghostship unlock`) lets
/// Bottleship change what is allowed.
pub const UNLOCK_SECONDS: i64 = 15 * 60;
/// Wrong codes in [`UNLOCK_SECONDS`] before codes are refused for that long.
pub const WRONG_CODES: usize = 5;
/// Wrong codes in a day before codes are refused until someone runs
/// `ghostship unlock` on the machine (slow guessing can't go on for months).
pub const WRONG_CODES_A_DAY: usize = 10;
const DAY: i64 = 24 * 60 * 60;
/// Used when `GHOSTSHIP_ALLOW` isn't set: readings only, no containers.
pub const DEFAULT_ALLOW: &str = "stats,temperatures,disks";

#[derive(Debug, Clone)]
pub struct Settings {
    /// The address it dials: Bottleship's, like `http://192.168.1.10:8585`
    /// or `https://example.com`.
    pub bottleship: String,
    pub allowed: Vec<String>,
    pub data: PathBuf,
    pub proc_dir: PathBuf,
    pub sys_dir: PathBuf,
    pub disks_dir: PathBuf,
    /// The host's journal folder, mounted read only (`GHOSTSHIP_JOURNAL`),
    /// for `system_logs`.
    pub journal: PathBuf,
    /// The host's system bus (`GHOSTSHIP_SYSTEM_BUS`), for its disks,
    /// network settings and accounts. Not `GHOSTSHIP_SYSTEMD`, which is the
    /// user's own bus with rootless Podman.
    pub system_bus: String,
    /// The Docker or Podman socket.
    pub socket: String,
    /// systemd's bus, for quadlets (`GHOSTSHIP_SYSTEMD`, like
    /// `unix:path=/run/dbus/system_bus_socket`); none: quadlets are refused.
    pub systemd: Option<String>,
    /// The subnets a sweep covers (`GHOSTSHIP_SUBNET`, step 44; up to
    /// [`crate::neighbours::MAX_SUBNETS`] since step 52): only set on the
    /// host, never from Bottleship. Empty: none.
    pub subnets: Vec<(std::net::Ipv4Addr, u8)>,
    /// Seconds between scheduled sweeps (`GHOSTSHIP_SWEEP_EVERY`, minutes):
    /// only set on the host, never from Bottleship.
    pub sweep_every: u64,
    /// Suricata's EVE log, in a read-only mount (`GHOSTSHIP_SURICATA_EVE`,
    /// step 50): only set on the host, never from Bottleship.
    pub suricata_eve: Option<PathBuf>,
    /// Folders of quadlet files to read for the container map
    /// (`GHOSTSHIP_QUADLETS`, step 51): only set on the host; at most
    /// [`MAX_QUADLET_FOLDERS`], each an existing folder.
    pub quadlets: Vec<PathBuf>,
    /// Folders holding compose files, watched for changes by host watch
    /// (`GHOSTSHIP_COMPOSE`, step 51c): host only, at most 4.
    pub compose: Vec<PathBuf>,
    /// The file the host's timer writes failed SSH logins to
    /// (`GHOSTSHIP_SSH_FILE`, step 51d): host only.
    pub ssh_file: Option<PathBuf>,
    /// The drive health file the host's SMART timer writes
    /// (`GHOSTSHIP_DRIVES_FILE`, step 49d-3): host only.
    pub drives_file: Option<PathBuf>,
    /// The file the host's timer writes the count of waiting package
    /// updates to (`GHOSTSHIP_UPDATES_FILE`): host only.
    pub updates_file: Option<PathBuf>,
    /// Where the host's timer writes `podman auto-update --dry-run --format
    /// json` (`GHOSTSHIP_AUTOUPDATE_FILE`), for Podman older than the
    /// libpod auto-update call (C2): host only.
    pub autoupdate_file: Option<PathBuf>,
    /// The machine's own registry login files (`GHOSTSHIP_REGISTRY_AUTH`,
    /// one or two, comma separated, the first winning): read, never
    /// written. Host only.
    pub registry_auth: Vec<PathBuf>,
    /// Registries at home that may be reached on a private address
    /// (`GHOSTSHIP_REGISTRY_HOSTS`, comma separated host names). Host only.
    pub registry_hosts: Vec<String>,
    /// An address asked for every few minutes so an outside monitor knows
    /// this machine is alive (`GHOSTSHIP_HEARTBEAT`): host only.
    pub heartbeat: Option<String>,
    /// The system services Ghostship may read, and act on with
    /// `unit_control` (`GHOSTSHIP_UNITS`, step 49d-2): only set on the host,
    /// never from Bottleship; at most [`ghostship_proto::units::MAX_UNITS`].
    pub units: Vec<String>,
    /// The switches read over SNMP with `snmp` (`GHOSTSHIP_SNMP`, S2): only
    /// set on the host, never from Bottleship; at most
    /// [`ghostship_proto::snmp::MAX_SWITCHES`]. Holds their communities, so
    /// it is never printed or sent.
    pub snmp: Vec<crate::snmp::Target>,
    /// The network checks (`GHOSTSHIP_CHECKS`): only set on the host, never
    /// from Bottleship; at most [`ghostship_proto::MAX_CHECKS`].
    pub checks: Vec<crate::checks::Spec>,
    /// Folders Ghostship may write quadlet stacks in (`GHOSTSHIP_STACKS`,
    /// C3): at most [`MAX_QUADLET_FOLDERS`], each stack one subfolder.
    pub stacks: Vec<PathBuf>,
    /// The one folder for compose stacks Ghostship owns
    /// (`GHOSTSHIP_COMPOSE_STACKS`, C3), at the same path as on the host.
    pub compose_stacks: Option<PathBuf>,
    /// Folders of the machine a stack may mount besides its own
    /// (`GHOSTSHIP_STACK_BIND_ROOTS`, host paths, at most
    /// [`ghostship_proto::stacks::powers::MAX_BIND_ROOTS`]).
    pub stack_bind_roots: Vec<String>,
    /// Where each `GHOSTSHIP_STACKS` folder is on the host
    /// (`GHOSTSHIP_STACKS_HOST`, same order), so a unit is known to be made
    /// from this stack's files. Empty: the standard `.../containers/systemd/bottleship`.
    pub stacks_host: Vec<String>,
}

/// The effective user id in the text of `/proc/self/status` (its `Uid:` line:
/// real, effective, saved, filesystem).
pub fn effective_uid(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

/// `unit_control` and the changes to the host itself only when Ghostship isn't root: polkit's rule names the
/// `ghostship` user, and root is never checked by polkit.
pub fn control_user_ok(word: &str, uid: Option<u32>) -> Result<(), String> {
    match uid {
        Some(0) | None => Err(format!(
            "GHOSTSHIP_ALLOW has \"{word}\", which needs Ghostship to run as the ghostship user, not root (polkit never checks root, so the rule would protect nothing); see the guide"
        )),
        Some(_) => Ok(()),
    }
}

/// `GHOSTSHIP_UNITS`: a comma list of at most
/// [`ghostship_proto::units::MAX_UNITS`] service names (like
/// `jellyfin.service`), or why not. A name that isn't a plain service, or is
/// on the deny list (SSH, the bus, systemd itself, container engines), stops
/// Ghostship rather than being quietly left out.
pub fn unit_list(text: &str) -> Result<Vec<String>, String> {
    let mut units: Vec<String> = Vec::new();
    for name in text
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        if !ghostship_proto::units::service_name_ok(name) {
            return Err(format!(
                "GHOSTSHIP_UNITS has \"{}\", which isn't a plain service name like jellyfin.service",
                name.chars().take(40).collect::<String>()
            ));
        }
        if ghostship_proto::units::unit_denied(name) {
            return Err(format!(
                "GHOSTSHIP_UNITS has \"{name}\", which Ghostship never touches (SSH, the system bus, systemd, polkit and container engines could lock you out)"
            ));
        }
        if !units.iter().any(|known| known == name) {
            units.push(name.to_string());
        }
    }
    if units.len() > ghostship_proto::units::MAX_UNITS {
        return Err(format!(
            "GHOSTSHIP_UNITS names {} services; at most {} are read",
            units.len(),
            ghostship_proto::units::MAX_UNITS
        ));
    }
    Ok(units)
}

/// The subnets the service check may use, or why not: at least one, and
/// none of them Docker's default bridge (the check would knock on
/// containers).
pub fn services_subnet(subnets: &[(std::net::Ipv4Addr, u8)]) -> Result<(), String> {
    if subnets.is_empty() {
        return Err(
            "GHOSTSHIP_ALLOW has \"services\", which needs GHOSTSHIP_SUBNET, like 192.168.1.0/24"
                .to_string(),
        );
    }
    if subnets
        .iter()
        .any(|(network, _)| network.octets()[..2] == [172, 17])
    {
        return Err(
            "GHOSTSHIP_SUBNET has Docker's own bridge network: name the home network instead"
                .to_string(),
        );
    }
    Ok(())
}

/// `stack_write` only with what it needs (C3): `stack_read`; a stacks
/// folder with systemd's bus and not as root (polkit never checks root, as
/// for `unit_control`), or a compose stacks folder.
pub fn stack_write_ok(
    allowed: &[String],
    stacks: &[PathBuf],
    compose: Option<&Path>,
    systemd: Option<&str>,
    uid: Option<u32>,
) -> Result<(), String> {
    if !allowed.iter().any(|word| word == "stack_write") {
        return Ok(());
    }
    if !allowed.iter().any(|word| word == "stack_read") {
        return Err(
            "GHOSTSHIP_ALLOW has \"stack_write\", which needs \"stack_read\" too (a stack is read before it is changed)"
                .to_string(),
        );
    }
    if stacks.is_empty() && compose.is_none() {
        return Err(
            "GHOSTSHIP_ALLOW has \"stack_write\", which needs GHOSTSHIP_STACKS (quadlets) or GHOSTSHIP_COMPOSE_STACKS (Docker compose); see the guide"
                .to_string(),
        );
    }
    if !stacks.is_empty() {
        if systemd.is_none() {
            return Err(
                "GHOSTSHIP_STACKS needs GHOSTSHIP_SYSTEMD, so stacks can be deployed through systemd; see the guide"
                    .to_string(),
            );
        }
        if matches!(uid, Some(0) | None) {
            return Err(
                "GHOSTSHIP_STACKS needs Ghostship to run as the ghostship user, not root (polkit never checks root, so the rule would protect nothing); see the guide"
                    .to_string(),
            );
        }
    }
    Ok(())
}

/// A folder Ghostship writes in: a real folder (not a link to one) it can
/// write, or why not.
pub fn writable_folder(setting: &str, folder: &Path) -> Result<(), String> {
    let shown = folder.display();
    match std::fs::symlink_metadata(folder) {
        Ok(found) if found.file_type().is_symlink() => Err(format!(
            "{setting} names {shown}, which is a link; name the folder itself"
        )),
        Ok(found) if found.is_dir() => rustix::fs::access(folder, rustix::fs::Access::WRITE_OK)
            .map_err(|_| {
                format!(
                    "{setting} names {shown}, which Ghostship can't write (check its owner; with SELinux, add SecurityLabelDisable=true to Ghostship's quadlet, see the guide)"
                )
            }),
        Ok(_) => Err(format!("{setting} names {shown}, which isn't a folder")),
        Err(_) => Err(format!(
            "{setting} names {shown}, which isn't a folder here (is it mounted?)"
        )),
    }
}

/// `GHOSTSHIP_STACKS`: at most [`MAX_QUADLET_FOLDERS`] writable folders.
pub fn stack_folders(text: &str) -> Result<Vec<PathBuf>, String> {
    let folders: Vec<PathBuf> = text
        .split(',')
        .map(str::trim)
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
        .collect();
    if folders.len() > MAX_QUADLET_FOLDERS {
        return Err(format!(
            "GHOSTSHIP_STACKS names {} folders; at most {MAX_QUADLET_FOLDERS}",
            folders.len()
        ));
    }
    for folder in &folders {
        writable_folder("GHOSTSHIP_STACKS", folder)?;
    }
    Ok(folders)
}

/// `GHOSTSHIP_STACK_BIND_ROOTS`: host folders a stack may mount, each
/// absolute, plain and outside the system's own folders.
pub fn bind_roots(text: &str) -> Result<Vec<String>, String> {
    use ghostship_proto::stacks::powers::{MAX_BIND_ROOTS, bind_root_ok};
    let roots: Vec<String> = text
        .split(',')
        .map(str::trim)
        .filter(|root| !root.is_empty())
        .map(|root| {
            if root.len() > 1 {
                root.trim_end_matches('/').to_string()
            } else {
                root.to_string()
            }
        })
        .collect();
    if roots.len() > MAX_BIND_ROOTS {
        return Err(format!(
            "GHOSTSHIP_STACK_BIND_ROOTS names {} folders; at most {MAX_BIND_ROOTS}",
            roots.len()
        ));
    }
    if let Some(root) = roots.iter().find(|root| !bind_root_ok(root)) {
        return Err(format!(
            "GHOSTSHIP_STACK_BIND_ROOTS names {root}, which is a system folder or not a plain full path; name folders like /srv/media"
        ));
    }
    Ok(roots)
}

/// A bind root may not hold Ghostship's own stack or quadlet folders (nor
/// sit inside one): a stack mounting it could rewrite stacks.
/// `own`: those folders, as Ghostship and the host name them.
pub fn bind_roots_apart(roots: &[String], own: &[String]) -> Result<(), String> {
    let inside = |inner: &str, outer: &str| {
        let outer = outer.trim_end_matches('/');
        let inner = inner.trim_end_matches('/');
        inner == outer || inner.starts_with(&format!("{outer}/"))
    };
    for root in roots {
        if let Some(folder) = own
            .iter()
            .find(|folder| inside(folder, root) || inside(root, folder))
        {
            return Err(format!(
                "GHOSTSHIP_STACK_BIND_ROOTS names {root}, which holds or is inside Ghostship's own stacks folder {folder}; name folders apart from it"
            ));
        }
    }
    Ok(())
}

/// `GHOSTSHIP_STACKS_HOST`: the host path of each stacks folder, full and
/// plain, as many as `GHOSTSHIP_STACKS` names (or none).
pub fn stacks_host(text: &str, stacks: usize) -> Result<Vec<String>, String> {
    let paths: Vec<String> = text
        .split(',')
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(|path| path.trim_end_matches('/').to_string())
        .collect();
    if paths.is_empty() {
        return Ok(paths);
    }
    if paths.len() != stacks {
        return Err(format!(
            "GHOSTSHIP_STACKS_HOST names {} folders, but GHOSTSHIP_STACKS names {stacks}; name the host folder of each, in the same order",
            paths.len()
        ));
    }
    if let Some(path) = paths.iter().find(|path| {
        ghostship_proto::stacks::powers::normalise(path).as_deref() != Some(path.as_str())
            || !path.starts_with('/')
    }) {
        return Err(format!(
            "GHOSTSHIP_STACKS_HOST names {path}, which isn't a plain full path"
        ));
    }
    Ok(paths)
}

/// `GHOSTSHIP_COMPOSE_STACKS`: one writable folder, as a full path.
pub fn compose_stacks_folder(text: &str) -> Result<Option<PathBuf>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let folder = PathBuf::from(text);
    if !folder.is_absolute() {
        return Err(format!(
            "GHOSTSHIP_COMPOSE_STACKS needs a full path, mounted at the same path as on the host, like /srv/bottleship/compose (not {text})"
        ));
    }
    writable_folder("GHOSTSHIP_COMPOSE_STACKS", &folder)?;
    Ok(Some(folder))
}

/// The most quadlet folders read.
pub const MAX_QUADLET_FOLDERS: usize = 4;

/// `GHOSTSHIP_QUADLETS`: a comma list of existing folders, or why not.
pub fn quadlet_folders(text: &str) -> Result<Vec<PathBuf>, String> {
    folders("GHOSTSHIP_QUADLETS", text)
}

/// A setting's comma list of at most [`MAX_QUADLET_FOLDERS`] existing
/// folders, or why not.
fn folders(setting: &str, text: &str) -> Result<Vec<PathBuf>, String> {
    let folders: Vec<PathBuf> = text
        .split(',')
        .map(str::trim)
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
        .collect();
    if folders.len() > MAX_QUADLET_FOLDERS {
        return Err(format!(
            "{setting} names {} folders; at most {MAX_QUADLET_FOLDERS} are read",
            folders.len()
        ));
    }
    if let Some(missing) = folders.iter().find(|folder| !folder.is_dir()) {
        return Err(format!(
            "{setting} names {}, which isn't a folder here (is it mounted?)",
            missing.display()
        ));
    }
    Ok(folders)
}

impl Settings {
    /// From the environment. Refuses an `GHOSTSHIP_ALLOW` it doesn't know,
    /// so a typo never quietly allows less (or more) than meant.
    pub fn from_env() -> Result<Self, String> {
        let get =
            |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_string());
        let allowed: Vec<String> = get("GHOSTSHIP_ALLOW", DEFAULT_ALLOW)
            .split(',')
            .map(|word| word.trim().to_ascii_lowercase())
            .filter(|word| !word.is_empty())
            .collect();
        if let Some(unknown) = allowed.iter().find(|word| !KNOWN.contains(&word.as_str())) {
            return Err(format!(
                "GHOSTSHIP_ALLOW has \"{unknown}\", which this Ghostship doesn't know. It knows: {}",
                KNOWN.join(", ")
            ));
        }
        // A sweep needs its subnet; one that's wrong stops Ghostship, like an
        // unknown allow word, rather than sweeping the wrong range.
        let subnets = match std::env::var("GHOSTSHIP_SUBNET") {
            Ok(text) if !text.trim().is_empty() => crate::neighbours::subnets(&text)?,
            _ => Vec::new(),
        };
        // The service check (step 52) knocks only inside the host's own
        // subnet, never Docker's default bridge.
        if allowed.iter().any(|word| word == "services") {
            services_subnet(&subnets)?;
        }
        if allowed.iter().any(|word| word == "sweep") && subnets.is_empty() {
            return Err(
                "GHOSTSHIP_ALLOW has \"sweep\", which needs GHOSTSHIP_SUBNET, like 192.168.1.0/24"
                    .to_string(),
            );
        }
        let sweep_every = crate::neighbours::sweep_every(&get("GHOSTSHIP_SWEEP_EVERY", ""))?;
        let suricata_eve = std::env::var("GHOSTSHIP_SURICATA_EVE")
            .ok()
            .map(|path| path.trim().to_string())
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        if allowed.iter().any(|word| word == "suricata")
            && !suricata_eve.as_ref().is_some_and(|path| path.is_absolute())
        {
            return Err(
                "GHOSTSHIP_ALLOW has \"suricata\", which needs GHOSTSHIP_SURICATA_EVE: the full path of Suricata's eve.json in a read-only mount, like /suricata/eve.json"
                    .to_string(),
            );
        }
        let quadlets = quadlet_folders(&get("GHOSTSHIP_QUADLETS", ""))?;
        let compose = folders("GHOSTSHIP_COMPOSE", &get("GHOSTSHIP_COMPOSE", ""))?;
        let ssh_file = std::env::var("GHOSTSHIP_SSH_FILE")
            .ok()
            .map(|path| path.trim().to_string())
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        let drives_file = std::env::var("GHOSTSHIP_DRIVES_FILE")
            .ok()
            .map(|path| path.trim().to_string())
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        if allowed.iter().any(|word| word == "drives")
            && !drives_file.as_ref().is_some_and(|path| path.is_absolute())
        {
            return Err(
                "GHOSTSHIP_ALLOW has \"drives\", which needs GHOSTSHIP_DRIVES_FILE: the full path of the file the host's SMART timer writes, in a read-only mount, like /smart/drives.json"
                    .to_string(),
            );
        }
        let updates_file = std::env::var("GHOSTSHIP_UPDATES_FILE")
            .ok()
            .map(|path| path.trim().to_string())
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        if updates_file
            .as_ref()
            .is_some_and(|path| !path.is_absolute())
        {
            return Err(
                "GHOSTSHIP_UPDATES_FILE needs the full path of the file the host's timer writes, like /updates/updates.json"
                    .to_string(),
            );
        }
        let autoupdate_file = std::env::var("GHOSTSHIP_AUTOUPDATE_FILE")
            .ok()
            .map(|path| path.trim().to_string())
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        if autoupdate_file
            .as_ref()
            .is_some_and(|path| !path.is_absolute())
        {
            return Err(
                "GHOSTSHIP_AUTOUPDATE_FILE needs the full path of the file the host's timer writes, like /updates/autoupdate.json"
                    .to_string(),
            );
        }
        let registry_auth: Vec<PathBuf> = get("GHOSTSHIP_REGISTRY_AUTH", "")
            .split(',')
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .collect();
        if registry_auth.len() > 2 || registry_auth.iter().any(|path| !path.is_absolute()) {
            return Err(
                "GHOSTSHIP_REGISTRY_AUTH takes one or two full paths, comma separated, like /auth/auth.json"
                    .to_string(),
            );
        }
        let registry_hosts = registry_host_list(&get("GHOSTSHIP_REGISTRY_HOSTS", ""))?;
        let heartbeat = crate::checks::parse_heartbeat(&get("GHOSTSHIP_HEARTBEAT", ""))?;
        let units = unit_list(&get("GHOSTSHIP_UNITS", ""))?;
        if (allowed.iter().any(|word| word == "unit_control")) && units.is_empty() {
            return Err(
                "GHOSTSHIP_ALLOW has \"unit_control\", which needs GHOSTSHIP_UNITS, like jellyfin.service,plexmediaserver.service"
                    .to_string(),
            );
        }
        // polkit never checks root, so control would be no boundary at all.
        let controls = |word: &&String| {
            *word == "unit_control" || ghostship_proto::host_changes::WORDS.contains(&word.as_str())
        };
        if let Some(word) = allowed.iter().find(controls) {
            control_user_ok(
                word,
                effective_uid(&std::fs::read_to_string("/proc/self/status").unwrap_or_default()),
            )?;
        }
        let snmp = crate::snmp::parse_list(&get("GHOSTSHIP_SNMP", ""))?;
        if allowed.iter().any(|word| word == "snmp") && snmp.is_empty() {
            return Err(
                "GHOSTSHIP_ALLOW has \"snmp\", which needs GHOSTSHIP_SNMP, like core=192.168.1.2@community (the switch's read-only community)"
                    .to_string(),
            );
        }
        let checks = crate::checks::parse_list(&get("GHOSTSHIP_CHECKS", ""))?;
        let stacks = stack_folders(&get("GHOSTSHIP_STACKS", ""))?;
        let compose_stacks = compose_stacks_folder(&get("GHOSTSHIP_COMPOSE_STACKS", ""))?;
        let stack_bind_roots = bind_roots(&get("GHOSTSHIP_STACK_BIND_ROOTS", ""))?;
        let stacks_host = stacks_host(&get("GHOSTSHIP_STACKS_HOST", ""), stacks.len())?;
        {
            let mut own: Vec<String> = stacks_host.clone();
            own.extend(
                stacks
                    .iter()
                    .chain(compose_stacks.iter())
                    .chain(quadlets.iter())
                    .chain(compose.iter())
                    .map(|folder| folder.to_string_lossy().into_owned()),
            );
            bind_roots_apart(&stack_bind_roots, &own)?;
        }
        let systemd = std::env::var("GHOSTSHIP_SYSTEMD")
            .ok()
            .map(|address| address.trim().to_string())
            .filter(|address| !address.is_empty());
        stack_write_ok(
            &allowed,
            &stacks,
            compose_stacks.as_deref(),
            systemd.as_deref(),
            effective_uid(&std::fs::read_to_string("/proc/self/status").unwrap_or_default()),
        )?;
        Ok(Self {
            stacks,
            compose_stacks,
            stack_bind_roots,
            stacks_host,
            units,
            snmp,
            checks,
            subnets,
            sweep_every,
            suricata_eve,
            quadlets,
            compose,
            ssh_file,
            drives_file,
            updates_file,
            autoupdate_file,
            registry_auth,
            registry_hosts,
            heartbeat,
            bottleship: get("GHOSTSHIP_BOTTLESHIP", "")
                .trim_end_matches('/')
                .to_string(),
            allowed,
            data: PathBuf::from(get("GHOSTSHIP_DATA", "/data")),
            proc_dir: PathBuf::from(get("GHOSTSHIP_PROC", "/proc")),
            sys_dir: PathBuf::from(get("GHOSTSHIP_SYS", "/sys")),
            disks_dir: PathBuf::from(get("GHOSTSHIP_DISKS", "/disks")),
            journal: PathBuf::from(get("GHOSTSHIP_JOURNAL", "/journal")),
            system_bus: get(
                "GHOSTSHIP_SYSTEM_BUS",
                "unix:path=/run/dbus/system_bus_socket",
            ),
            socket: get("GHOSTSHIP_SOCKET", "/var/run/docker.sock"),
            systemd,
        })
    }

    pub fn allows(&self, what: &str) -> bool {
        self.allowed.iter().any(|word| word == what)
    }

    /// Waits until this word is allowed, looking every 15 seconds.
    pub async fn wait_for(&self, what: &str) {
        while !self.allows_now(what) {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
        }
    }

    /// Whether it is allowed right now, with what was changed from
    /// Bottleship: for work that goes on apart from the connection. Not
    /// paired: no.
    pub fn allows_now(&self, what: &str) -> bool {
        Paired::load(&self.state_file())
            .is_some_and(|paired| paired.allowed(self).iter().any(|word| word == what))
    }

    pub fn state_file(&self) -> PathBuf {
        self.data.join("ghostship.json")
    }
}

/// What pairing left: kept in `/data/ghostship.json`, readable by Ghostship
/// only.
#[derive(Clone, Serialize, Deserialize)]
pub struct Paired {
    pub bottleship: String,
    pub machine: String,
    pub bottleship_key: [u8; KEY_LEN],
    pub own_private: [u8; KEY_LEN],
    pub own_public: [u8; KEY_LEN],
    /// The authenticator secret (RFC 4648 base32), used from step 44b.
    pub totp_secret: String,
    pub paired_at: i64,
    /// What is allowed, once changed from Bottleship (step 44b). `None`:
    /// `GHOSTSHIP_ALLOW`.
    #[serde(default)]
    pub allowed: Option<Vec<String>>,
    /// The [`CODE_ONLY`] words the code turned on that `GHOSTSHIP_ALLOW`
    /// doesn't have, and those it turned off that it has (#628). Apart from
    /// `allowed`, so a list saved before these existed takes nothing away.
    #[serde(default)]
    pub code_on: Vec<String>,
    #[serde(default)]
    pub code_off: Vec<String>,
    /// Changes to `allowed` are open until then.
    #[serde(default)]
    pub unlocked_until: Option<i64>,
    /// When wrong authenticator codes were given lately.
    #[serde(default)]
    pub wrong_codes: Vec<i64>,
    /// Too many wrong codes in a day: codes are refused until someone runs
    /// `ghostship unlock` on this machine.
    #[serde(default)]
    pub codes_refused: bool,
    /// The time step of the last code that unlocked: that code, and any
    /// older one, is refused after (#220).
    #[serde(default)]
    pub last_code_step: Option<i64>,
    /// Whether `ghostship qr` has shown the authenticator (#444 B): until
    /// then codes are refused, since nobody can have one. Pairings from
    /// before #444 showed it while pairing.
    #[serde(default = "shown_while_pairing")]
    pub qr_shown: bool,
}

/// Saved states from before #444 had their QR code shown when they paired.
fn shown_while_pairing() -> bool {
    true
}

/// Why a code is refused before `ghostship qr` has been run (#444 B).
pub const NO_AUTHENTICATOR_YET: &str = "this host's own Ghostship code isn't set up yet (it is a separate code, not the one for signing in to Bottleship): run ghostship qr on the host and scan it";

impl std::fmt::Debug for Paired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Paired")
            .field("bottleship", &self.bottleship)
            .field("machine", &self.machine)
            .finish_non_exhaustive()
    }
}

/// The answer to a change asked for while changes are locked.
pub const LOCKED: &str = "changes are locked: give this host's own Ghostship code first";

/// Removes the trial files of [`Paired::can_save`] beside `path`.
fn remove_trials(path: &Path) {
    let start = path.with_extension("json.trial");
    let (Some(folder), Some(start)) = (path.parent(), start.file_name().and_then(|n| n.to_str()))
    else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(start))
        {
            // One that stays only matters if its name comes up again.
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

impl Paired {
    /// What it allows now: the changed list if there is one, else
    /// `GHOSTSHIP_ALLOW`. The [`HOST_ONLY`] words are always the host's own
    /// setting: nothing from Bottleship turns them on or off.
    pub fn allowed(&self, settings: &Settings) -> Vec<String> {
        let mut list = self
            .allowed
            .clone()
            .unwrap_or_else(|| settings.allowed.clone());
        list.retain(|word| {
            !HOST_ONLY.contains(&word.as_str()) && !CODE_ONLY.contains(&word.as_str())
        });
        for word in HOST_ONLY {
            if settings.allows(word) {
                list.push(word.to_string());
            }
        }
        for word in CODE_ONLY {
            if self.code_word_on(word, settings) {
                list.push(word.to_string());
            }
        }
        list
    }

    fn code_word_on(&self, word: &str, settings: &Settings) -> bool {
        let among = |list: &[String]| list.iter().any(|one| one == word);
        if settings.allows(word) {
            !among(&self.code_off)
        } else {
            among(&self.code_on)
        }
    }

    /// Forgets what the code turned off once `GHOSTSHIP_ALLOW` no longer has
    /// it: written there again later, it counts again. Whether any was.
    pub fn forget_old_offs(&mut self, settings: &Settings) -> bool {
        let before = self.code_off.len();
        self.code_off.retain(|word| settings.allows(word));
        self.code_off.len() != before
    }

    pub fn unlocked(&self, now: i64) -> bool {
        self.unlocked_until.is_some_and(|until| until > now)
    }

    /// Checks an authenticator code: right, it opens [`UNLOCK_SECONDS`];
    /// wrong ones are counted, and after [`WRONG_CODES`] none is accepted
    /// for a while. The caller saves the result.
    pub fn try_unlock(&mut self, code: &str, now: i64) -> Result<(), &'static str> {
        // Nobody can have a code yet: not a wrong guess, so not counted.
        if !self.qr_shown {
            return Err(NO_AUTHENTICATOR_YET);
        }
        if self.codes_refused {
            return Err(
                "too many wrong codes: run ghostship unlock on the machine to allow codes again",
            );
        }
        // Times from the future (a clock that jumped back) don't count for ever.
        self.wrong_codes.retain(|at| now - at < DAY && *at <= now);
        if self.wrong_codes.len() >= WRONG_CODES_A_DAY {
            self.codes_refused = true;
            eprintln!(
                "Codes refused: {WRONG_CODES_A_DAY} wrong ones in a day. Run ghostship unlock on this machine to allow them again."
            );
            return Err(
                "too many wrong codes: run ghostship unlock on the machine to allow codes again",
            );
        }
        let lately = self
            .wrong_codes
            .iter()
            .filter(|at| now - **at < UNLOCK_SECONDS)
            .count();
        if lately >= WRONG_CODES {
            return Err(
                "too many wrong codes lately: wait 15 minutes, or run ghostship unlock on the machine",
            );
        }
        // A used step from the future (the clock was set back) would refuse
        // every code until then: it is ignored (#220).
        let this_step = now.div_euclid(crate::totp::STEP);
        if self.last_code_step.is_some_and(|last| last > this_step + 1) {
            self.last_code_step = None;
        }
        let step = crate::totp::matched_step(&self.totp_secret, code, now);
        if step.is_some() && step <= self.last_code_step {
            // Still unlocked: the same code again (saving twice) is fine,
            // but it doesn't open any longer. Once locked, a used code is
            // refused (#220).
            if self.unlocked(now) {
                return Ok(());
            }
            return Err(ghostship_proto::CODE_USED_ALREADY);
        }
        if let Some(step) = step {
            self.last_code_step = Some(step);
            self.wrong_codes.clear();
            self.unlocked_until = Some(now + UNLOCK_SECONDS);
            Ok(())
        } else {
            self.wrong_codes.push(now);
            eprintln!(
                "A wrong authenticator code came from Bottleship ({} in the last day).",
                self.wrong_codes.len()
            );
            Err(ghostship_proto::CODE_WRONG)
        }
    }

    /// Checks a code for one change to the host itself: it opens nothing, and
    /// a code used before is refused even while other changes are unlocked.
    /// The caller saves the result.
    pub fn code_for_one(&mut self, code: &str, now: i64) -> Result<(), &'static str> {
        let was = self.unlocked_until.take();
        let answer = self.try_unlock(code, now);
        self.unlocked_until = was;
        answer
    }

    /// A new allow list, only while unlocked and only known words.
    ///
    /// `ready`: the [`CODE_ONLY`] words this machine has what they need for
    /// ([`crate::by_code::ready`]). Refused, nothing has changed.
    pub fn set_allowed(
        &mut self,
        words: &[String],
        settings: &Settings,
        ready: &[String],
        now: i64,
    ) -> Result<(), String> {
        if !self.unlocked(now) {
            return Err(LOCKED.to_string());
        }
        let changed = self.code_words_changed(words, settings);
        let asked = |word: &str| {
            words
                .iter()
                .any(|one| one.trim().eq_ignore_ascii_case(word))
        };
        for word in changed.iter().filter(|word| asked(word)) {
            if !ready.iter().any(|one| one == word) {
                return Err(format!(
                    "\"{word}\" needs something this machine's Ghostship isn't given yet: put the file from this host's page on it first"
                ));
            }
            let with = match *word {
                "identify" => "services",
                "sweep" | "services" => "devices",
                _ => continue,
            };
            if !asked(with) {
                return Err(format!("\"{word}\" also needs \"{with}\": tick both"));
            }
        }
        self.set_list(words)?;
        for word in changed {
            let (on, by_host) = (asked(word), settings.allows(word));
            self.code_on.retain(|one| one != word);
            self.code_off.retain(|one| one != word);
            if on && !by_host {
                self.code_on.push(word.to_string());
            } else if !on && by_host {
                self.code_off.push(word.to_string());
            }
        }
        Ok(())
    }

    /// The new list once a passkey approved it (#610). It never turns a
    /// [`CODE_ONLY`] word on or off: a Bottleship that is broken into could
    /// ask for the passkey during a sign-in.
    pub fn set_approved(&mut self, words: &[String], settings: &Settings) -> Result<(), String> {
        self.passkey_may(words, settings)?;
        self.set_list(words)
    }

    /// Whether a passkey may approve this list at all.
    pub fn passkey_may(&self, words: &[String], settings: &Settings) -> Result<(), String> {
        match self.code_words_changed(words, settings).first() {
            Some(word) => Err(format!(
                "only this host's own Ghostship code turns \"{word}\" on or off, not a passkey"
            )),
            None => Ok(()),
        }
    }

    /// The [`CODE_ONLY`] words this list has otherwise than they are now.
    fn code_words_changed(&self, words: &[String], settings: &Settings) -> Vec<&'static str> {
        CODE_ONLY
            .into_iter()
            .filter(|word| {
                let asked = words
                    .iter()
                    .any(|one| one.trim().eq_ignore_ascii_case(word));
                asked != self.code_word_on(word, settings)
            })
            .collect()
    }

    /// Keeps the list, without the words that aren't in its power.
    fn set_list(&mut self, words: &[String]) -> Result<(), String> {
        let mut list: Vec<String> = Vec::new();
        for word in words {
            let word = word.trim().to_ascii_lowercase();
            // Only the machine's own GHOSTSHIP_ALLOW gives the first ones;
            // the others are kept apart (`code_on`, `code_off`).
            if HOST_ONLY.contains(&word.as_str()) || CODE_ONLY.contains(&word.as_str()) {
                continue;
            }
            if !KNOWN.contains(&word.as_str()) {
                return Err(format!(
                    "this Ghostship doesn't know \"{}\"",
                    word.chars().take(20).collect::<String>()
                ));
            }
            if !list.contains(&word) {
                list.push(word);
            }
        }
        self.allowed = Some(list);
        Ok(())
    }

    pub fn keypair(&self) -> Keypair {
        Keypair {
            private: self.own_private,
            public: self.own_public,
        }
    }

    pub fn load(path: &Path) -> Option<Self> {
        let text = std::fs::read(path).ok()?;
        serde_json::from_slice(&text).ok()
    }

    /// Whether [`Paired::save`] will work here.
    pub fn can_save(path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // Its own name for each process: `ghostship status` may ask while
        // another one pairs. One left behind by a process that was cut off
        // is removed.
        let trial = path.with_extension(format!("json.trial-{}", std::process::id()));
        remove_trials(path);
        // Made and removed, never written through a leftover or a link.
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&trial)?;
        match std::fs::remove_file(&trial) {
            // Another process cleaned up at this moment: it was made.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            done => done,
        }
    }

    /// Written to a new file, owner-only, then moved into place.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let part = path.with_extension("json.part");
        // A leftover (or a link someone put there) is removed, never written
        // through: the new file is made fresh, owner-only.
        match std::fs::remove_file(&part) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&part)?;
        file.write_all(&serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?)?;
        file.sync_all()?;
        std::fs::rename(&part, path)?;
        // Saved; making the folder's change durable is best effort (a
        // failure here doesn't mean the keys weren't saved).
        if let Some(folder) = path.parent()
            && let Err(error) = std::fs::File::open(folder).and_then(|folder| folder.sync_all())
        {
            eprintln!(
                "The keys were saved, but {} couldn't be synced: {error}",
                folder.display()
            );
        }
        Ok(())
    }

    /// Whether this is the same pairing (a new pairing gives new keys).
    pub fn same_as(&self, other: &Self) -> bool {
        self.bottleship == other.bottleship
            && self.machine == other.machine
            && self.bottleship_key == other.bottleship_key
            && self.own_public == other.own_public
    }

    pub fn forget(path: &Path) -> std::io::Result<()> {
        // Also from the copy of a run that goes on, which would bring it back.
        if let (Some(data), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str()))
        {
            crate::self_update::drop_copy(data, name);
        }
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// Owner-only, whole-or-nothing file writes now live in the engine crate
/// (the quadlet bookkeeping uses them too); kept here under the old name.
pub use ghostship_engine::files::write_private;

/// `GHOSTSHIP_REGISTRY_HOSTS`: host names only (no addresses, ports or
/// paths), at most 20.
fn registry_host_list(text: &str) -> Result<Vec<String>, String> {
    let hosts: Vec<String> = text
        .split(',')
        .map(|host| host.trim().to_ascii_lowercase())
        .filter(|host| !host.is_empty())
        .collect();
    let ok = hosts.len() <= 20
        && hosts.iter().all(|host| {
            host.len() <= 253
                && host.contains(|c: char| c.is_ascii_alphabetic())
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
                && !host.starts_with(['.', '-'])
        });
    if ok {
        Ok(hosts)
    } else {
        Err("GHOSTSHIP_REGISTRY_HOSTS takes up to 20 host names, comma separated, like registry.home.example".to_string())
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn bind_roots_stay_apart_from_the_stacks_folders() {
        let own = vec![
            "/home/someone/.config/containers/systemd/bottleship".to_string(),
            "/srv/bottleship/compose".to_string(),
        ];
        assert!(bind_roots_apart(&["/srv/media".to_string()], &own).is_ok());
        // Holding a stacks folder, or inside one.
        assert!(bind_roots_apart(&["/srv".to_string()], &own).is_err());
        assert!(bind_roots_apart(&["/srv/bottleship/compose/books".to_string()], &own).is_err());
        assert!(bind_roots_apart(&["/srv/bottleship/compose".to_string()], &own).is_err());
        // A name that only starts the same is apart.
        assert!(bind_roots_apart(&["/srv/bottleship/compose2".to_string()], &own).is_ok());
    }

    #[test]
    fn base32_matches_the_rfc() {
        assert_eq!(base32(b""), "");
        assert_eq!(base32(b"f"), "MY");
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
    }

    #[test]
    fn state_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ghostship.json");
        let pair = Keypair::generate().unwrap();
        let paired = Paired {
            bottleship: "http://x".into(),
            machine: "m1".into(),
            bottleship_key: pair.public,
            own_private: pair.private,
            own_public: pair.public,
            totp_secret: "AAAA".into(),
            paired_at: 1,
            allowed: None,
            code_on: Vec::new(),
            code_off: Vec::new(),
            unlocked_until: None,
            wrong_codes: Vec::new(),
            codes_refused: false,
            last_code_step: None,
            qr_shown: true,
        };
        paired.save(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(Paired::load(&path).unwrap().machine, "m1");
        Paired::forget(&path).unwrap();
        assert!(Paired::load(&path).is_none());
        Paired::forget(&path).unwrap();
    }

    #[test]
    fn an_unlock_code_works_once() {
        let pair = Keypair::generate().unwrap();
        // Made here, so no secret-looking text sits in the source.
        let made = base32(&[7u8; 20]);
        let secret = made.as_str();
        let mut paired = Paired {
            bottleship: "http://x".into(),
            machine: "m1".into(),
            bottleship_key: pair.public,
            own_private: pair.private,
            own_public: pair.public,
            totp_secret: secret.into(),
            paired_at: 1,
            allowed: None,
            code_on: Vec::new(),
            code_off: Vec::new(),
            unlocked_until: None,
            wrong_codes: Vec::new(),
            codes_refused: false,
            last_code_step: None,
            qr_shown: true,
        };
        let now = 1_800_000_000;
        let code = crate::totp::code_for(secret, now).unwrap();
        assert!(paired.try_unlock(&code, now).is_ok());
        // Locked again on the host, then the same code sent again (#220).
        paired.unlocked_until = None;
        assert!(paired.try_unlock(&code, now + 20).is_err());
        assert_eq!(paired.unlocked_until, None);
        // An older one is refused too; the next one works.
        let older = crate::totp::code_for(secret, now - 30).unwrap();
        assert!(paired.try_unlock(&older, now + 20).is_err());
        let next = crate::totp::code_for(secret, now + 30).unwrap();
        assert!(paired.try_unlock(&next, now + 30).is_ok());
    }

    /// #444 B: until `ghostship qr` has shown the authenticator, nobody can
    /// have a code, so Bottleship's codes are refused without counting as
    /// wrong; once shown, the right code opens as before.
    #[test]
    fn codes_wait_until_the_qr_code_has_been_shown() {
        let made = base32(&[9u8; 20]);
        let mut paired = paired_with(&made);
        paired.qr_shown = false;
        let now = 1_800_000_000;
        let code = crate::totp::code_for(&made, now).unwrap();
        for _ in 0..(WRONG_CODES_A_DAY + 2) {
            assert_eq!(paired.try_unlock(&code, now), Err(NO_AUTHENTICATOR_YET));
        }
        assert!(paired.wrong_codes.is_empty());
        assert!(!paired.codes_refused);
        assert!(!paired.unlocked(now));
        paired.qr_shown = true;
        assert!(paired.try_unlock(&code, now).is_ok());
        assert!(paired.unlocked(now));
    }

    /// A state saved before #444 has no `qr_shown`: it showed its QR code
    /// while pairing, so its codes keep working after the update.
    #[test]
    fn a_state_from_before_the_qr_command_counts_as_shown() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ghostship.json");
        let mut paired = paired_with("AAAA");
        paired.qr_shown = false;
        paired.save(&path).unwrap();
        let mut saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        saved.as_object_mut().unwrap().remove("qr_shown");
        std::fs::write(&path, saved.to_string()).unwrap();
        assert!(Paired::load(&path).unwrap().qr_shown);
    }

    fn paired_with(secret: &str) -> Paired {
        let pair = Keypair::generate().unwrap();
        Paired {
            bottleship: "http://x".into(),
            machine: "m1".into(),
            bottleship_key: pair.public,
            own_private: pair.private,
            own_public: pair.public,
            totp_secret: secret.into(),
            paired_at: 1,
            allowed: None,
            code_on: Vec::new(),
            code_off: Vec::new(),
            unlocked_until: None,
            wrong_codes: Vec::new(),
            codes_refused: false,
            last_code_step: None,
            qr_shown: true,
        }
    }

    #[test]
    fn a_change_to_the_host_needs_a_code_of_its_own() {
        let made = base32(&[7u8; 20]);
        let mut paired = paired_with(&made);
        let now = 1_800_000_000;
        let code = crate::totp::code_for(&made, now).unwrap();
        assert!(paired.code_for_one(&code, now).is_ok());
        // It unlocked nothing.
        assert!(!paired.unlocked(now));
        // Even while other changes are unlocked, a used one is refused.
        let next = crate::totp::code_for(&made, now + 30).unwrap();
        assert!(paired.try_unlock(&next, now + 30).is_ok());
        let until = paired.unlocked_until;
        assert_eq!(
            paired.code_for_one(&next, now + 31),
            Err(ghostship_proto::CODE_USED_ALREADY)
        );
        assert_eq!(paired.unlocked_until, until);
    }

    #[test]
    fn a_used_code_is_accepted_while_unlocked_without_opening_longer() {
        let made = base32(&[7u8; 20]);
        let mut paired = paired_with(&made);
        let now = 1_800_000_000;
        let code = crate::totp::code_for(&made, now).unwrap();
        assert!(paired.try_unlock(&code, now).is_ok());
        let until = paired.unlocked_until;
        assert!(until.is_some());
        // Saving twice with the same code: fine, and no longer open.
        assert!(paired.try_unlock(&code, now + 10).is_ok());
        assert_eq!(paired.unlocked_until, until);
        assert!(paired.wrong_codes.is_empty());
        // Once locked, it is refused as used already, not as a wrong code.
        // (`now` is on a step's start, so the code still matches 20 s on.)
        paired.unlocked_until = Some(now + 15);
        assert_eq!(
            paired.try_unlock(&code, now + 20),
            Err(ghostship_proto::CODE_USED_ALREADY)
        );
        assert!(paired.wrong_codes.is_empty());
    }

    #[test]
    fn a_used_step_far_in_the_future_is_ignored() {
        let made = base32(&[7u8; 20]);
        let mut paired = paired_with(&made);
        let now = 1_800_000_000;
        // The clock was set back after a code was used.
        paired.last_code_step = Some(now / crate::totp::STEP + 5_000);
        let code = crate::totp::code_for(&made, now).unwrap();
        assert!(paired.try_unlock(&code, now).is_ok());
        assert_eq!(paired.last_code_step, Some(now / crate::totp::STEP));
    }

    #[test]
    fn the_service_check_needs_a_home_subnet() {
        let home = (std::net::Ipv4Addr::new(192, 168, 1, 0), 24);
        let bridge = (std::net::Ipv4Addr::new(172, 17, 0, 0), 24);
        assert!(services_subnet(&[]).is_err());
        assert!(services_subnet(&[bridge]).is_err());
        assert!(services_subnet(&[home, bridge]).is_err());
        assert!(services_subnet(&[home]).is_ok());
    }

    #[test]
    fn the_hosts_code_or_file_turns_sweeping_on_or_off() {
        let pair = Keypair::generate().unwrap();
        let mut paired = Paired {
            bottleship: "http://x".into(),
            machine: "m1".into(),
            bottleship_key: pair.public,
            own_private: pair.private,
            own_public: pair.public,
            totp_secret: "AAAA".into(),
            paired_at: 1,
            allowed: None,
            code_on: Vec::new(),
            code_off: Vec::new(),
            unlocked_until: Some(100),
            wrong_codes: Vec::new(),
            codes_refused: false,
            last_code_step: None,
            qr_shown: true,
        };
        let mut host = Settings {
            bottleship: String::new(),
            allowed: vec!["stats".into()],
            data: PathBuf::new(),
            proc_dir: PathBuf::new(),
            sys_dir: PathBuf::new(),
            disks_dir: PathBuf::new(),
            journal: PathBuf::new(),
            system_bus: String::new(),
            socket: String::new(),
            systemd: None,
            subnets: Vec::new(),
            sweep_every: crate::neighbours::SWEEP_SECONDS,
            suricata_eve: None,
            quadlets: Vec::new(),
            compose: Vec::new(),
            ssh_file: None,
            drives_file: None,
            updates_file: None,
            autoupdate_file: None,
            registry_auth: Vec::new(),
            registry_hosts: Vec::new(),
            heartbeat: None,
            units: Vec::new(),
            snmp: Vec::new(),
            checks: Vec::new(),
            stacks: Vec::new(),
            compose_stacks: None,
            stack_bind_roots: Vec::new(),
            stacks_host: Vec::new(),
        };
        // The machine has nothing to sweep: refused, and nothing changed.
        let ready = words(&["hostwatch"]);
        let sweep = words(&["stats", "devices", "sweep"]);
        assert!(paired.set_allowed(&sweep, &host, &ready, 50).is_err());
        assert_eq!(paired.allowed(&host), vec!["stats"]);
        // It has: the code turns it on, and off again.
        let ready = words(&["sweep", "services", "identify", "hostwatch"]);
        paired.set_allowed(&sweep, &host, &ready, 50).unwrap();
        assert_eq!(paired.allowed(&host), vec!["stats", "devices", "sweep"]);
        paired
            .set_allowed(&words(&["stats"]), &host, &ready, 50)
            .unwrap();
        assert_eq!(paired.allowed(&host), vec!["stats"]);
        // Never without what it needs beside it.
        for alone in ["sweep", "services", "identify"] {
            let asked = words(&["stats", alone]);
            assert!(paired.set_allowed(&asked, &host, &ready, 50).is_err());
        }
        // One the host's own file has: the code turns it off too, until the
        // file has lost it and got it back.
        host.allowed.push("hostwatch".into());
        assert_eq!(paired.allowed(&host), vec!["stats", "hostwatch"]);
        paired
            .set_allowed(&words(&["stats"]), &host, &ready, 60)
            .unwrap();
        assert_eq!(paired.allowed(&host), vec!["stats"]);
        assert!(!paired.forget_old_offs(&host));
        host.allowed.retain(|word| word != "hostwatch");
        assert!(paired.forget_old_offs(&host));
        host.allowed.push("hostwatch".into());
        assert_eq!(paired.allowed(&host), vec!["stats", "hostwatch"]);
        // A passkey changes the rest of the list, never one of these.
        assert!(paired.set_approved(&words(&["stats"]), &host).is_err());
        let kept = words(&["stats", "devices", "hostwatch"]);
        paired.set_approved(&kept, &host).unwrap();
        assert_eq!(paired.allowed(&host), kept);
        // The stack words (C3) too: never from Bottleship, even unlocked.
        paired
            .set_allowed(
                &words(&["stats", "hostwatch", "stack_read", "stack_write"]),
                &host,
                &ready,
                50,
            )
            .unwrap();
        assert!(
            !paired
                .allowed(&host)
                .iter()
                .any(|word| word.starts_with("stack"))
        );
        host.allowed.push("stack_read".into());
        paired
            .set_allowed(&words(&["stats"]), &host, &ready, 60)
            .unwrap();
        assert!(
            paired
                .allowed(&host)
                .iter()
                .any(|word| word == "stack_read")
        );
    }

    #[test]
    fn only_the_hosts_code_or_file_turns_suricata_on_or_off() {
        let pair = Keypair::generate().unwrap();
        let mut paired = Paired {
            bottleship: "http://x".into(),
            machine: "m1".into(),
            bottleship_key: pair.public,
            own_private: pair.private,
            own_public: pair.public,
            totp_secret: "AAAA".into(),
            paired_at: 1,
            allowed: None,
            code_on: Vec::new(),
            code_off: Vec::new(),
            unlocked_until: None,
            wrong_codes: Vec::new(),
            codes_refused: false,
            last_code_step: None,
            qr_shown: true,
        };
        let mut host = Settings {
            bottleship: String::new(),
            allowed: vec!["stats".into()],
            data: PathBuf::new(),
            proc_dir: PathBuf::new(),
            sys_dir: PathBuf::new(),
            disks_dir: PathBuf::new(),
            journal: PathBuf::new(),
            system_bus: String::new(),
            socket: String::new(),
            systemd: None,
            subnets: Vec::new(),
            sweep_every: crate::neighbours::SWEEP_SECONDS,
            suricata_eve: Some(PathBuf::from("/suricata/eve.json")),
            quadlets: Vec::new(),
            compose: Vec::new(),
            ssh_file: None,
            drives_file: None,
            updates_file: None,
            autoupdate_file: None,
            registry_auth: Vec::new(),
            registry_hosts: Vec::new(),
            heartbeat: None,
            units: Vec::new(),
            snmp: Vec::new(),
            checks: Vec::new(),
            stacks: Vec::new(),
            compose_stacks: None,
            stack_bind_roots: Vec::new(),
            stacks_host: Vec::new(),
        };
        let ready = words(&["suricata"]);
        let with = words(&["stats", "suricata"]);
        // Locked: no change at all without a code, nor with a passkey.
        assert!(paired.set_allowed(&with, &host, &ready, 10).is_err());
        assert!(paired.set_approved(&with, &host).is_err());
        // Unlocked with a code.
        paired.unlocked_until = Some(100);
        paired.set_allowed(&with, &host, &ready, 50).unwrap();
        assert_eq!(paired.allowed(&host), with);
        // In the host's file as well: there once, and the code still turns
        // it off.
        host.allowed.push("suricata".into());
        assert_eq!(paired.allowed(&host), with);
        paired
            .set_allowed(&words(&["stats"]), &host, &ready, 60)
            .unwrap();
        assert_eq!(paired.allowed(&host), vec!["stats"]);
        // A list saved before these words could change takes nothing away.
        let old: Paired = serde_json::from_value(serde_json::json!({
            "bottleship": "http://x", "machine": "m1", "bottleship_key": pair.public,
            "own_private": pair.private, "own_public": pair.public,
            "totp_secret": "AAAA", "paired_at": 1, "allowed": ["stats"],
        }))
        .unwrap();
        assert_eq!(old.allowed(&host), with);
        assert!(KNOWN.contains(&"suricata"));
    }

    #[test]
    fn control_is_refused_for_root_or_an_unreadable_user() {
        let status = "Name:\tghostship\nUid:\t1001\t1001\t1001\t1001\n";
        assert_eq!(effective_uid(status), Some(1001));
        assert!(control_user_ok("unit_control", effective_uid(status)).is_ok());
        let root = "Uid:\t0\t0\t0\t0\n";
        assert!(control_user_ok("unit_control", effective_uid(root)).is_err());
        // A setuid-style mix: the effective one counts.
        assert!(control_user_ok("unit_control", effective_uid("Uid:\t1000\t0\t0\t0\n")).is_err());
        assert!(control_user_ok("unit_control", effective_uid("")).is_err());
    }

    #[test]
    fn the_unit_list_has_limits_and_a_deny_list() {
        assert_eq!(
            unit_list(" jellyfin.service, caddy.service,jellyfin.service ").unwrap(),
            vec!["jellyfin.service", "caddy.service"]
        );
        assert!(unit_list("").unwrap().is_empty());
        assert!(unit_list("docker.service").is_err());
        assert!(unit_list("sshd.service").is_err());
        assert!(unit_list("app@1.service").is_err());
        assert!(unit_list("jellyfin").is_err());
        assert!(unit_list("../x.service").is_err());
        let many: Vec<String> = (0..17).map(|n| format!("app{n}.service")).collect();
        assert!(unit_list(&many.join(",")).is_err());
        assert!(unit_list(&many[..16].join(",")).is_ok());
    }

    #[test]
    fn only_the_host_gives_unit_control() {
        let pair = Keypair::generate().unwrap();
        let mut paired = Paired {
            bottleship: "http://x".into(),
            machine: "m1".into(),
            bottleship_key: pair.public,
            own_private: pair.private,
            own_public: pair.public,
            totp_secret: "AAAA".into(),
            paired_at: 1,
            allowed: None,
            code_on: Vec::new(),
            code_off: Vec::new(),
            unlocked_until: Some(100),
            wrong_codes: Vec::new(),
            codes_refused: false,
            last_code_step: None,
            qr_shown: true,
        };
        let mut host = Settings {
            bottleship: String::new(),
            allowed: vec!["stats".into()],
            data: PathBuf::new(),
            proc_dir: PathBuf::new(),
            sys_dir: PathBuf::new(),
            disks_dir: PathBuf::new(),
            journal: PathBuf::new(),
            system_bus: String::new(),
            socket: String::new(),
            systemd: None,
            subnets: Vec::new(),
            sweep_every: crate::neighbours::SWEEP_SECONDS,
            suricata_eve: None,
            quadlets: Vec::new(),
            compose: Vec::new(),
            ssh_file: None,
            drives_file: None,
            updates_file: None,
            autoupdate_file: None,
            registry_auth: Vec::new(),
            registry_hosts: Vec::new(),
            heartbeat: None,
            units: vec!["jellyfin.service".into()],
            snmp: Vec::new(),
            checks: Vec::new(),
            stacks: Vec::new(),
            compose_stacks: None,
            stack_bind_roots: Vec::new(),
            stacks_host: Vec::new(),
        };
        // Bottleship may ask for units (read), never for control.
        paired
            .set_allowed(&words(&["stats", "units", "unit_control"]), &host, &[], 50)
            .unwrap();
        assert_eq!(paired.allowed(&host), vec!["stats", "units"]);
        host.allowed.push("unit_control".into());
        paired
            .set_allowed(&words(&["stats"]), &host, &[], 60)
            .unwrap();
        assert_eq!(paired.allowed(&host), vec!["stats", "unit_control"]);
        assert!(KNOWN.contains(&"units") && KNOWN.contains(&"unit_control"));
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|word| (*word).to_string()).collect()
    }

    #[test]
    fn stack_write_needs_its_folders() {
        let both = words(&["containers", "stack_read", "stack_write"]);
        let stacks = [PathBuf::from("/stacks")];
        let bus = Some("unix:path=/run/systemd/private");
        // Without stack_write nothing is needed.
        assert!(stack_write_ok(&words(&["stack_read"]), &[], None, None, Some(0)).is_ok());
        // No folder at all.
        assert!(stack_write_ok(&both, &[], None, bus, Some(1000)).is_err());
        // A stacks folder without systemd, or as root.
        assert!(stack_write_ok(&both, &stacks, None, None, Some(1000)).is_err());
        assert!(stack_write_ok(&both, &stacks, None, bus, Some(0)).is_err());
        assert!(stack_write_ok(&both, &stacks, None, bus, None).is_err());
        // stack_write without stack_read.
        let alone = words(&["containers", "stack_write"]);
        assert!(stack_write_ok(&alone, &stacks, None, bus, Some(1000)).is_err());
        // Rootless with systemd: fine. Compose alone needs no systemd.
        assert!(stack_write_ok(&both, &stacks, None, bus, Some(1000)).is_ok());
        assert!(
            stack_write_ok(
                &both,
                &[],
                Some(Path::new("/srv/bottleship/compose")),
                None,
                Some(0)
            )
            .is_ok()
        );
    }

    #[test]
    fn stacks_folders_must_be_writable_folders() {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("stacks");
        std::fs::create_dir(&folder).unwrap();
        let file = place.path().join("file");
        std::fs::write(&file, "x").unwrap();
        let link = place.path().join("link");
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        let text = |path: &Path| path.display().to_string();
        assert_eq!(stack_folders(&text(&folder)).unwrap(), vec![folder.clone()]);
        for bad in [&file, &link, &place.path().join("missing")] {
            let why = stack_folders(&text(bad)).unwrap_err();
            assert!(why.contains("GHOSTSHIP_STACKS"), "{why}");
        }
        let five = vec![text(&folder); 5].join(",");
        assert!(stack_folders(&five).unwrap_err().contains("at most"));
        // The compose folder: a full path, and a folder.
        assert!(bind_roots("/srv/media, /mnt/disk1/").unwrap() == ["/srv/media", "/mnt/disk1"]);
        for bad in [
            "/",
            "/etc",
            "/var/lib/docker",
            "/home/sam",
            "relative",
            "/srv/../etc",
        ] {
            assert!(bind_roots(bad).is_err(), "{bad}");
        }
        assert!(stacks_host("", 2).unwrap().is_empty());
        assert!(stacks_host("/etc/containers/systemd/bottleship", 2).is_err());
        assert!(stacks_host("/x/../y", 1).is_err());
        assert!(compose_stacks_folder("relative/compose").is_err());
        assert_eq!(compose_stacks_folder("").unwrap(), None);
        assert_eq!(
            compose_stacks_folder(&text(&folder)).unwrap(),
            Some(folder.clone())
        );
        let why = compose_stacks_folder(&text(&link)).unwrap_err();
        assert!(why.contains("GHOSTSHIP_COMPOSE_STACKS"), "{why}");
    }
}
