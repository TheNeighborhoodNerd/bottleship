//! Ghostship's own file on a host, whole, for what the owner ticked (#624).
//!
//! Some permissions can only be given on the host itself
//! ([`ghostship_proto::HOST_ONLY_WORDS`]), and several need more than their
//! word: a mount, a setting, the host's network, or a rule for polkit. This
//! writes the finished file and the commands around it. Bottleship changes
//! nothing by itself: a person puts it on the host.
//!
//! Every file also has what most of [`ghostship_proto::CODE_ONLY_WORDS`] read
//! (#628), ticked or not (not the host's own network, nor the system bus with
//! Podman in one's own account: those open more than they show; nor lldpd's
//! and libvirt's sockets, see `Lines::of`), so the host's own code can turn those on later
//! with no new file. A line for something this host doesn't have is taken
//! out before Ghostship starts ([`MAY_BE_THERE`]).
//!
//! What each word needs is what `ghostship/src/config.rs` checks when it
//! starts, and what docs/GHOSTSHIP.md says.

use ghostship_proto::own_file::OwnFile;
use std::net::Ipv4Addr;

use super::live::HostPasskeys;
use super::words;

/// How Ghostship runs on the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Podman as root: a file in `/etc/containers/systemd`.
    RootPodman,
    /// Podman as a person's own account.
    OwnPodman,
    /// `docker run`.
    Docker,
}

/// What goes into the file. Everything here is checked before it gets here
/// ([`words_asked`], [`subnets_ok`], [`units_ok`]), so nothing typed can add
/// a line or a command.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    pub address: String,
    /// The pairing code; empty for a host that has paired.
    pub code: String,
    pub keys: String,
    pub allow: Vec<String>,
    /// What the host allows now: rules it no longer needs are taken away.
    pub before: Vec<String>,
    pub subnet: String,
    pub units: Vec<String>,
    /// Folders of the host's other disks ([`disks_known`]), a line each.
    pub disks: Vec<String>,
    /// What a paired host's Ghostship was started with (#685), where it
    /// could say: the new file keeps it.
    pub own: Option<OwnFile>,
}

/// The volume every new file keeps the data in.
const DATA_VOLUME: &str = "ghostship-data";

/// Where the host keeps Ghostship's data, if it may stand in a file and a
/// command an admin copies to the host. It came from the host, and what is
/// written there is given to Ghostship (`:U` changes its owner), so only a
/// place named for Ghostship goes in.
#[must_use]
pub fn data_source(own: &OwnFile) -> Option<&str> {
    let text = own.data.as_deref()?;
    // A longer one was cut on the way, and a cut path is another path.
    if text.chars().count() >= ghostship_proto::own_file::MAX_LINE {
        return None;
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
    let named = |part: &str| part.to_ascii_lowercase().contains("ghostship");
    let fits = if let Some(rest) = text.strip_prefix('/') {
        rest.chars().all(|c| plain(c) || "/@+".contains(c)) && data_folder(rest)
    } else {
        text.starts_with(|c: char| c.is_ascii_alphanumeric())
            && text.chars().all(plain)
            && named(text)
    };
    fits.then_some(text)
}

/// Whether the folder `/rest` is one made for Ghostship: its own name or the
/// one above says so, and it isn't among the system's. A home's account name
/// never counts.
fn data_folder(rest: &str) -> bool {
    let parts: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
    if parts
        .iter()
        .any(|part| matches!(*part, "" | "." | ".." | "systemd" | ".ssh"))
    {
        return false;
    }
    let system = match parts.as_slice() {
        ["var", "lib", "containers" | "docker", ..] => true,
        ["var", "lib", ..] => false,
        [first, ..] => {
            first.starts_with("lib")
                || [
                    "etc", "usr", "bin", "sbin", "boot", "dev", "proc", "sys", "run", "nix", "var",
                ]
                .contains(first)
        }
        [] => true,
    };
    let account = (parts.first() == Some(&"home")).then_some(1);
    !system
        && parts.iter().enumerate().rev().take(2).any(|(at, part)| {
            Some(at) != account
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
                && part.to_ascii_lowercase().contains("ghostship")
        })
}

/// Whether `place` is `/data`, however it is written: the engine evens out a
/// path before it mounts there.
fn at_data(place: &str) -> bool {
    let mut parts = Vec::new();
    for part in place.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    place.starts_with('/') && parts == ["data"]
}

/// Whether `place` in the host's file may be `/data`: it is, or it begins
/// with a systemd specifier (`%h/../data`), which only that host can read.
fn may_be_data(place: &str) -> bool {
    place.starts_with('%') || at_data(place)
}

/// Whether a line of the host's file says what holds `/data`.
fn holds_data(line: &str) -> bool {
    if let Some(volume) = line.strip_prefix("Volume=") {
        // With no colon it is the place itself, and the volume has no name.
        let mut parts = volume.split(':');
        let first = parts.next();
        return parts.next().or(first).is_some_and(may_be_data);
    }
    line.strip_prefix("Mount=").is_some_and(|mount| {
        mount.split(',').any(|part| {
            part.split_once('=').is_some_and(|(name, place)| {
                matches!(name, "dst" | "destination" | "target") && may_be_data(place)
            })
        })
    })
}

/// The `AutoUpdate=` to keep, if the host had one Podman knows.
#[must_use]
pub fn auto_update(own: &OwnFile) -> Option<&'static str> {
    ["registry", "local"]
        .into_iter()
        .find(|how| own.auto_update.as_deref() == Some(*how))
}

/// Puts what the host has into the new file and the commands before it.
fn keep(kind: Kind, own: &OwnFile, file: &mut String, prepare: &mut String) {
    if let Some(source) = data_source(own) {
        *file = file.replace(
            &[DATA_VOLUME, ":/data"].concat(),
            &[source, ":/data"].concat(),
        );
        *prepare = if source.starts_with('/') {
            // A folder is no volume: it is given to the user itself.
            prepare
                .replace(
                    &["docker volume create ", DATA_VOLUME, " >/dev/null\n"].concat(),
                    "",
                )
                .replace(
                    &[
                        "\"$(docker volume inspect -f '{{.Mountpoint}}' ",
                        DATA_VOLUME,
                        ")\"",
                    ]
                    .concat(),
                    source,
                )
        } else {
            prepare.replace(DATA_VOLUME, source)
        };
    }
    if kind != Kind::Docker
        && let Some(how) = auto_update(own)
        && let Some(image) = file.find("\nImage=")
        && let Some(end) = file[image + 1..].find('\n')
    {
        file.insert_str(image + 1 + end, &["\nAutoUpdate=", how].concat());
    }
    // #683: where the host has AppArmor's limit off, it stays off.
    if own.unconfined && !file.contains("apparmor=unconfined") {
        let (after, line) = match kind {
            Kind::Docker => (
                "--security-opt no-new-privileges:true \\",
                ["\n  ", words::APPARMOR_DOCKER, " \\"].concat(),
            ),
            _ => (
                "\nNoNewPrivileges=true",
                ["\n", words::APPARMOR_PODMAN].concat(),
            ),
        };
        if let Some(at) = file.find(after) {
            file.insert_str(at + after.len(), &line);
        }
    }
}

/// The tag after our own image's name in `image`, if it is ours.
fn our_tag(image: &str) -> Option<&str> {
    let ours = words::IMAGE.rsplit_once(':').map(|(name, _)| name);
    let (name, tag) = image.rsplit_once(':')?;
    (Some(name) == ours).then_some(tag)
}

/// Whether what a tag names changes over time. `nightly-<commit>` and a
/// version don't: a file that keeps one updates nothing.
fn moves(tag: &str) -> bool {
    matches!(tag, "latest" | "nightly")
}

/// Whether `line` only pins our own image to what the new file is meant to
/// replace.
fn older_release(line: &str) -> bool {
    line.strip_prefix("Image=")
        .and_then(our_tag)
        .is_some_and(|tag| !moves(tag))
}

/// The image a paired host's own file follows, when it is ours under a tag
/// that moves: the new file keeps it.
fn followed_image(own: &OwnFile) -> Option<&str> {
    own.lines.iter().find_map(|line| {
        line.strip_prefix("Image=")
            .filter(|image| our_tag(image).is_some_and(moves))
    })
}

/// The variables both files set. The host's values aren't seen, so whether
/// they differ can't be told: the page names them to be compared.
#[must_use]
pub fn yours_to_compare(own: &OwnFile, file: &str) -> Vec<String> {
    let new = ghostship_proto::own_file::settings(file);
    let mut names: Vec<String> = Vec::new();
    for line in &own.lines {
        if new.contains(line)
            && let Some(name) = line
                .strip_prefix("Environment=")
                .and_then(|rest| rest.strip_suffix("=…"))
            && name != "GHOSTSHIP_PAIR_CODE"
            && !names.iter().any(|had| had == name)
        {
            names.push(name.to_string());
        }
    }
    names
}

/// The settings of the host's own file that the new one doesn't have.
#[must_use]
pub fn yours_left_out(own: &OwnFile, file: &str) -> Vec<String> {
    let new = ghostship_proto::own_file::settings(file);
    let mut left: Vec<String> = Vec::new();
    for line in &own.lines {
        // A hidden value can't be compared: the line is listed, unless it
        // is a variable, which [`yours_to_compare`] names.
        let spelled = line.replace("apparmor:unconfined", "apparmor=unconfined");
        let same =
            new.contains(&spelled) && (line.starts_with("Environment=") || !line.ends_with("=…"));
        if same
            || left.contains(line)
            || holds_data(line)
            || (line.starts_with("AutoUpdate=") && auto_update(own).is_some())
            || line.starts_with("Environment=GHOSTSHIP_PAIR_CODE=")
            || older_release(line)
        {
            continue;
        }
        left.push(line.clone());
    }
    left
}

/// The file and the commands around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Steps {
    /// Run once before the file is put in place; empty when nothing is needed.
    pub prepare: String,
    pub file: String,
    /// Run after the file is in place. Empty for Docker, whose file is the command.
    pub start: String,
    /// Words this way of running can't have, left out of the file.
    pub left_out: Vec<&'static str>,
    /// Folders of disks this way of running can't give: no line in the file.
    pub disks_left_out: Vec<String>,
}

/// Stands in the file until the person writes the switch's own community.
/// It never passes through Bottleship.
const SNMP_LINE: &str = "GHOSTSHIP_SNMP=core=192.168.1.2@COMMUNITY";
const SUBNET_UNKNOWN: &str = "192.168.1.0/24";
const UNIT_UNKNOWN: &str = "CHANGE-ME.service";
const JOURNAL_GROUP: &str = "JOURNAL_GROUP";
const SURICATA_GROUP: &str = "SURICATA_GROUP";
const LLDP_GROUP: &str = "LLDP_GROUP";
const BUS: &str = "/run/dbus/system_bus_socket";
const ROOT_FILE: &str = "/etc/containers/systemd/ghostship.container";
const OWN_FILE: &str = "~/.config/containers/systemd/ghostship.container";

/// Words that need the host's polkit to say yes to a system service. For
/// Ghostship in a person's own account they are left out: the rule would give
/// every program that account runs the same power.
const SYSTEM_POWERS: [&str; 4] = [
    "unit_control",
    "disks_change",
    "network_change",
    "accounts_change",
];

/// The words asked for, in Bottleship's own spelling and order, and the ones
/// added because one of them needs it.
#[must_use]
pub fn words_asked<S: AsRef<str>>(asked: &[S]) -> (Vec<String>, Vec<&'static str>) {
    let has = |word: &str| asked.iter().any(|one| one.as_ref() == word);
    let mut added: Vec<&'static str> = Vec::new();
    for (word, needs) in [
        ("stack_write", "stack_read"),
        ("disks_change", "disks_read"),
        ("network_change", "network_read"),
        ("accounts_change", "accounts_read"),
        ("identify", "services"),
    ] {
        if has(word) && !has(needs) {
            added.push(needs);
        }
    }
    let list = ghostship_proto::ALLOW_WORDS
        .iter()
        .filter(|word| **word != ghostship_proto::import_files::WORD)
        .filter(|word| has(word) || added.contains(word))
        .map(|word| (*word).to_string())
        .collect();
    (list, added)
}

/// Home subnets as `GHOSTSHIP_SUBNET` takes them, tidied: at most four
/// private ranges, none wider than a /22 (ghostship/src/neighbours.rs).
#[must_use]
pub fn subnets_ok(text: &str) -> Option<String> {
    let mut out = Vec::new();
    for part in text
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        let (address, prefix) = part.split_once('/')?;
        let address: Ipv4Addr = address.parse().ok()?;
        let prefix: u8 = prefix.parse().ok()?;
        if !address.is_private() || !(22..=30).contains(&prefix) {
            return None;
        }
        let network = u32::from(address) & (u32::MAX << (32 - u32::from(prefix)));
        out.push(format!("{}/{prefix}", Ipv4Addr::from(network)));
    }
    (!out.is_empty() && out.len() <= 4).then(|| out.join(","))
}

/// The home subnet to offer, from Bottleship's own address on it.
#[must_use]
pub fn subnet_guess(address: &str) -> String {
    let host = address
        .rsplit("://")
        .next()
        .unwrap_or_default()
        .split([':', '/'])
        .next()
        .unwrap_or_default();
    match host.parse::<Ipv4Addr>() {
        Ok(found) if found.is_private() => {
            let [a, b, c, _] = found.octets();
            format!("{a}.{b}.{c}.0/24")
        }
        _ => String::new(),
    }
}

/// Service names as `GHOSTSHIP_UNITS` takes them, or none if one is wrong.
#[must_use]
pub fn units_ok(text: &str) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for name in text
        .split([',', ' ', '\n'])
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        if !ghostship_proto::units::unit_allowed(name) {
            return None;
        }
        if !out.iter().any(|known| known == name) {
            out.push(name.to_string());
        }
    }
    (out.len() <= ghostship_proto::units::MAX_UNITS).then_some(out)
}

/// The folders of a host's other disks, where its readings tell: an older
/// file lets Ghostship find them by itself, named after their place. The names
/// come from the host, so only plain ones go into its file. Left out: what is
/// plugged in now and then, because Ghostship doesn't start without a folder
/// it is given.
#[must_use]
pub fn disks_known<S: AsRef<str>>(names: &[S]) -> Vec<String> {
    let plain = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['.', '-'])
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let Some(place) = name.as_ref().strip_prefix('/') else {
            continue;
        };
        let now_and_then = ["run/", "media/"].iter().any(|top| place.starts_with(top));
        let name = name.as_ref().to_string();
        if place.split('/').all(plain) && !now_and_then && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The disks among these that have a line in the host's file already: they
/// show under the name that line gives them.
#[must_use]
pub fn disks_with_a_line<S: AsRef<str>>(names: &[S]) -> Vec<&str> {
    names
        .iter()
        .map(AsRef::as_ref)
        .filter(|name| *name != "system" && !name.starts_with('/'))
        .collect()
}

/// Whether the file has a subnet, or names services, for these words.
#[must_use]
pub fn needs_subnet(allow: &[String]) -> bool {
    has_any(allow, &["sweep", "services"])
}
#[must_use]
pub fn needs_units(allow: &[String]) -> bool {
    has_any(allow, &["units", "unit_control"])
}

fn has_any(allow: &[String], words: &[&str]) -> bool {
    allow.iter().any(|word| words.contains(&word.as_str()))
}

/// What the host must have before this file starts, a sentence each.
#[must_use]
pub fn first(wanted: &Wanted) -> Vec<&'static str> {
    let has = |word: &str| has_any(&wanted.allow, &[word]);
    let mut out = Vec::new();
    if needs_subnet(&wanted.allow) && wanted.subnet.is_empty() {
        out.push(words::FILE_FIRST_SUBNET);
    }
    if has("unit_control") && wanted.units.is_empty() {
        out.push(words::FILE_FIRST_UNITS);
    }
    if has("sweep") && !has("devices") {
        out.push(words::FILE_FIRST_DEVICES);
    }
    for (word, text) in [
        ("snmp", words::FILE_FIRST_SNMP),
        ("suricata", words::FILE_FIRST_SURICATA),
        ("lldp", words::FILE_FIRST_LLDP),
        ("vms", words::FILE_FIRST_VMS),
        ("system_logs", words::FILE_FIRST_JOURNAL),
        ("drives", words::FILE_FIRST_DRIVES),
    ] {
        if has(word) {
            out.push(text);
        }
    }
    out
}

/// The passkeys as the file writes them: every one the host holds, whoever's
/// they are. `None` when Bottleship can't know them all (the host isn't
/// connected, is older, or hasn't said them yet): a file without them would
/// drop them, so the person must copy the line over.
#[must_use]
pub fn held_keys(host: Option<&HostPasskeys>) -> Option<String> {
    host.filter(|host| host.all).map(|host| host.keys.join(","))
}

/// Whether Ghostship runs as the host's own `ghostship` user (61500) for
/// these words, and not as the user its image has.
fn own_user(kind: Kind, allow: &[String]) -> bool {
    kind != Kind::OwnPodman
        && words::needs_own_user(allow.iter().map(String::as_str).filter(|word| {
            // Docker's compose stacks are no units, so no rule limits them.
            kind == Kind::RootPodman || *word != "stack_write"
        }))
}

/// The whole file for `kind`, with the commands around it.
#[must_use]
pub fn steps(kind: Kind, wanted: &Wanted) -> Steps {
    let left_out: Vec<&'static str> = if kind == Kind::OwnPodman {
        SYSTEM_POWERS
            .into_iter()
            .filter(|word| has_any(&wanted.allow, &[word]))
            .collect()
    } else {
        Vec::new()
    };
    let allow: Vec<String> = wanted
        .allow
        .iter()
        .filter(|word| !left_out.contains(&word.as_str()))
        .cloned()
        .collect();
    let list = allow.join(",");
    let more = Lines::of(kind, &allow, wanted);
    let own_user = own_user(kind, &allow);
    // A paired host stays on the tag it has; a new one goes with Bottleship.
    // (A match: `words::image` as a fallback would ask for a longer borrow.)
    let image = match wanted.own.as_ref().and_then(followed_image) {
        Some(theirs) => theirs,
        None => words::image(),
    };
    let made = match kind {
        Kind::RootPodman => words::rootful_quadlet,
        Kind::OwnPodman => words::podman_quadlet,
        Kind::Docker => words::snippet,
    }(&wanted.address, image, &wanted.code, &list, &wanted.keys);
    let mut file = String::new();
    for line in made.lines() {
        // A paired host needs no code.
        if wanted.code.is_empty() && line.contains("GHOSTSHIP_PAIR_CODE=") {
            continue;
        }
        let last = match kind {
            Kind::Docker => line.trim() == image,
            _ => line.starts_with("HealthCmd="),
        };
        if last {
            if kind == Kind::Docker && own_user {
                file.push_str("  --user 61500:61500 \\\n");
            }
            for one in &more.0 {
                file.push_str(&one.shown(kind));
                file.push('\n');
            }
        }
        file.push_str(line);
        file.push('\n');
    }
    let again = wanted.code.is_empty();
    let mut prepare = prepare(kind, &allow, wanted, own_user);
    if let Some(own) = &wanted.own {
        keep(kind, own, &mut file, &mut prepare);
    }
    Steps {
        prepare,
        file: match (kind, again) {
            // The name is taken by the one that runs now; its data stays.
            (Kind::Docker, true) => format!("docker rm -f ghostship\n{}", file.trim_end()),
            _ => file.trim_end().to_string(),
        },
        start: start(kind, &file, again, &wanted.disks),
        left_out,
        disks_left_out: wanted
            .disks
            .iter()
            .filter(|disk| {
                has_any(&allow, &["disks"])
                    && !more
                        .0
                        .iter()
                        .any(|line| matches!(line, Line::Disk(from, _) if from == *disk))
            })
            .cloned()
            .collect(),
    }
}

/// One thing the container is given.
enum Line {
    /// These, only on a host that has this path.
    If(&'static str, Vec<Line>),
    Network,
    Mount(String),
    /// A disk's folder, and its name under `/disks`.
    Disk(String, String),
    Setting(String),
    /// A group, by the name that stands in the file, and the command that
    /// prints its number.
    Group(&'static str, &'static str),
    /// Rootless Podman: the groups the account itself is in.
    KeepGroups,
    /// Docker with the system bus: AppArmor's limit off (#683).
    Unconfined,
}

impl Line {
    fn shown(&self, kind: Kind) -> String {
        if kind == Kind::Docker {
            return match self {
                Self::Network => "  --network host \\".to_string(),
                Self::Mount(text) => format!("  -v {text} \\"),
                Self::Disk(from, name) => words::DOCKER_DISK_LINE
                    .replace("/mnt/films", from)
                    .replace("/disks/films", &["/disks/", name].concat()),
                Self::Setting(text) => format!("  -e {text} \\"),
                Self::Group(_, command) => format!("  --group-add \"$({command})\" \\"),
                Self::KeepGroups => String::new(),
                Self::Unconfined => format!("  {} \\", words::APPARMOR_DOCKER),
                Self::If(path, lines) => {
                    let inner: Vec<String> = lines
                        .iter()
                        .map(|line| {
                            line.shown(kind)
                                .trim()
                                .trim_end_matches(" \\")
                                .replace('"', "")
                        })
                        .collect();
                    format!("  $(test -e {path} && echo \"{}\") \\", inner.join(" "))
                }
            };
        }
        match self {
            Self::Network => "Network=host".to_string(),
            Self::Mount(text) => format!("Volume={text}"),
            Self::Disk(from, name) => words::PODMAN_DISK_LINE
                .replace("/mnt/films", from)
                .replace("/disks/films", &["/disks/", name].concat()),
            Self::Setting(text) => format!("Environment={text}"),
            // Not `GroupAdd=`: Podman 4.9 (Ubuntu 24.04) refuses the whole
            // file for a line it doesn't know.
            Self::Group(name, _) => format!("PodmanArgs=--group-add={name}"),
            Self::KeepGroups => "PodmanArgs=--group-add=keep-groups".to_string(),
            Self::Unconfined => words::APPARMOR_PODMAN.to_string(),
            // Taken out again by the commands after the file.
            Self::If(_, lines) => lines
                .iter()
                .map(|line| line.shown(kind))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }
}

/// Never root's own group (0): it opens far more than that one thing. The
/// number that stands for nobody takes its place.
const JOURNAL_GROUP_IS: &str = "stat -c %g /var/log/journal | sed 's/^0$/65534/'";
const SURICATA_GROUP_IS: &str = "stat -c %g /srv/suricata/log | sed 's/^0$/65534/'";
const LLDP_GROUP_IS: &str = "stat -c %g /run/lldpd.socket | sed 's/^0$/65534/'";

/// The group each of these words needs: its word, the name in the file, the
/// command that prints its number, and its name as a command takes it.
const GROUPS: [(&str, &str, &str, &str); 3] = [
    (
        "system_logs",
        JOURNAL_GROUP,
        JOURNAL_GROUP_IS,
        "systemd-journal",
    ),
    (
        "suricata",
        SURICATA_GROUP,
        SURICATA_GROUP_IS,
        "\"$(stat -c %G /srv/suricata/log)\"",
    ),
    (
        "lldp",
        LLDP_GROUP,
        LLDP_GROUP_IS,
        "\"$(stat -c %G /run/lldpd.socket)\"",
    ),
];

/// Where Suricata's log, lldpd, libvirt, the kept system logs and the system
/// bus are, on a host that has them, and what stands in the lines for each
/// and in no other line.
const MAY_BE_THERE: [(&str, &[&str]); 5] = [
    ("/srv/suricata/log", &["/srv/suricata/log", "SURICATA_"]),
    ("/run/lldpd.socket", &["/run/lldpd.socket", LLDP_GROUP]),
    (LIBVIRT, &[LIBVIRT]),
    (JOURNAL, &[JOURNAL, JOURNAL_GROUP]),
    (BUS, &[BUS]),
];
const LIBVIRT: &str = "/run/libvirt/libvirt-sock-ro";
const JOURNAL: &str = "/var/log/journal";

struct Lines(Vec<Line>);

impl Lines {
    fn of(kind: Kind, allow: &[String], wanted: &Wanted) -> Self {
        let any = |words: &[&str]| has_any(allow, words);
        let mut out = Vec::new();
        if any(&["disks"]) {
            out.extend(disk_lines(kind, &wanted.disks));
        }
        // The host's own network opens what listens only on the host itself:
        // never without a word that needs it (the owner's choice, 2026-12-24).
        if any(&[
            "devices",
            "wake",
            "sweep",
            "services",
            "hostwatch",
            "suricata",
        ]) {
            out.push(Line::Network);
        }
        if needs_subnet(allow) {
            let subnet = Some(wanted.subnet.as_str())
                .filter(|subnet| !subnet.is_empty())
                .unwrap_or(SUBNET_UNKNOWN);
            out.push(Line::Setting(format!("GHOSTSHIP_SUBNET={subnet}")));
        }
        if any(&["snmp"]) {
            out.push(Line::Setting(SNMP_LINE.to_string()));
        }
        if any(&["drives"]) {
            out.push(Line::Mount(
                "/var/lib/ghostship-smart:/smart:ro".to_string(),
            ));
            out.push(Line::Setting(
                "GHOSTSHIP_DRIVES_FILE=/smart/drives.json".to_string(),
            ));
        }
        for (path, _) in MAY_BE_THERE {
            let mut lines = match path {
                "/srv/suricata/log" => vec![
                    Line::Mount(format!("{path}:/suricata:ro")),
                    Line::Setting("GHOSTSHIP_SURICATA_EVE=/suricata/eve.json".to_string()),
                ],
                JOURNAL => vec![Line::Mount(format!("{path}:/journal:ro"))],
                // Root Podman's file has the bus already, for its quadlets.
                BUS if kind == Kind::RootPodman => continue,
                // Sockets in /run are gone after a restart until lldpd or
                // libvirt makes them again. Where Ghostship starts without
                // one, Docker puts a folder in its place (lldpd then can't
                // start) and Podman gives up on Ghostship (tried with lldpd,
                // 2026-12-24): only for who asked for it.
                "/run/lldpd.socket" if !any(&["lldp"]) => continue,
                LIBVIRT if !any(&["vms"]) => continue,
                // There it can do more than look: only for who asked for it.
                BUS if kind == Kind::OwnPodman
                    && !any(&["disks_read", "network_read", "accounts_read"]) =>
                {
                    continue;
                }
                _ => vec![Line::Mount(format!("{path}:{path}"))],
            };
            // Rootless Podman confines nothing, so only Docker needs it here.
            if kind == Kind::Docker && path == BUS {
                lines.push(Line::Unconfined);
            }
            if kind != Kind::OwnPodman {
                lines.extend(
                    GROUPS
                        .iter()
                        .filter(|(_, _, number, _)| number.contains(path))
                        .map(|(_, name, number, _)| Line::Group(name, number)),
                );
            }
            out.push(Line::If(path, lines));
        }
        let services = kind == Kind::Docker && any(&["units", "unit_control"]);
        if services {
            out.push(Line::Setting(format!("GHOSTSHIP_SYSTEMD=unix:path={BUS}")));
        }
        if any(&["units", "unit_control"]) {
            let names = unit_names(wanted);
            if !wanted.units.is_empty() || any(&["unit_control"]) {
                out.push(Line::Setting(format!(
                    "GHOSTSHIP_UNITS={}",
                    names.join(",")
                )));
            }
        }
        if any(&["stack_write"]) {
            match kind {
                Kind::RootPodman => out.push(Line::Mount(
                    "/etc/containers/systemd/bottleship:/stacks".to_string(),
                )),
                Kind::OwnPodman => out.push(Line::Mount(
                    "%h/.config/containers/systemd/bottleship:/stacks".to_string(),
                )),
                Kind::Docker => {
                    let folder = "/srv/bottleship/compose";
                    out.push(Line::Mount(format!("{folder}:{folder}")));
                    out.push(Line::Setting(format!("GHOSTSHIP_COMPOSE_STACKS={folder}")));
                }
            }
            if kind != Kind::Docker {
                out.push(Line::Setting("GHOSTSHIP_STACKS=/stacks".to_string()));
            }
        }
        if kind == Kind::OwnPodman {
            // An administrator's account may read the logs already.
            out.push(Line::KeepGroups);
        }
        Self(out)
    }
}

/// A line for each disk, named after its folder; by its whole place when two
/// would have one name.
fn disk_lines(kind: Kind, disks: &[String]) -> Vec<Line> {
    let last = |disk: &str| disk.rsplit('/').next().unwrap_or_default().to_string();
    disks
        .iter()
        // Rootless Podman can't take a folder without what is mounted inside it, and taken
        // with that, "read-only" doesn't reach the inside: such a disk is left out.
        .filter(|disk| {
            let inside = [disk.as_str(), "/"].concat();
            kind != Kind::OwnPodman || !disks.iter().any(|other| other.starts_with(&inside))
        })
        .map(|disk| {
            let name = last(disk);
            let taken = disks.iter().filter(|other| last(other) == name).count() > 1;
            let name = match disk.trim_start_matches('/').replace('/', "-") {
                // The system disk's own name.
                whole if whole == "system" => "disk-system".to_string(),
                whole if taken || name == "system" => whole,
                _ => name,
            };
            Line::Disk(disk.clone(), name)
        })
        .collect()
}

fn unit_names(wanted: &Wanted) -> Vec<String> {
    if wanted.units.is_empty() {
        vec![UNIT_UNKNOWN.to_string()]
    } else {
        wanted.units.clone()
    }
}

/// The commands before the file: only what these words need.
fn prepare(kind: Kind, allow: &[String], wanted: &Wanted, own_user: bool) -> String {
    let has = |word: &str| has_any(allow, &[word]);
    let mut out: Vec<String> = Vec::new();
    if kind == Kind::OwnPodman {
        if has("stack_write") {
            out.push("mkdir -p ~/.config/containers/systemd/bottleship".to_string());
        }
        for (word, _, _, name) in GROUPS {
            if has(word) {
                out.push(format!("sudo usermod -aG {name} \"$USER\""));
            }
        }
        if has("drives") {
            // Reading a drive takes root, whoever Ghostship runs as.
            out.push(format!("sudo sh <<'ROOT'\n{}\nROOT", words::DRIVES_TIMER));
        }
        return out.join("\n");
    }
    if own_user {
        out.push(
            match kind {
                Kind::Docker => words::DOCKER_OWN_USER,
                _ => words::ROOTFUL_PREPARE,
            }
            .to_string(),
        );
    } else if kind == Kind::Docker && self::own_user(kind, &wanted.before) {
        // Back to the image's own user: without this it can't read its key,
        // and the pairing is lost. Podman's `:U` does it by itself.
        out.push(words::DOCKER_IMAGE_USER.to_string());
    }
    if has("drives") {
        out.push(words::DRIVES_TIMER.to_string());
    }
    if kind == Kind::Docker
        && !own_user
        && has_any(allow, &["disks_read", "network_read", "accounts_read"])
    {
        out.push(words::DOCKER_BUS_USER.to_string());
    }
    if has("stack_write") {
        match kind {
            Kind::Docker => {
                let (owner, other) = if own_user {
                    ("61500:61500", "65532:65532")
                } else {
                    ("65532:65532", "61500:61500")
                };
                // Stacks written as the other user come along. Only those:
                // an app's own data in the folder keeps its owner.
                out.push(format!(
                    "mkdir -p /srv/bottleship/compose && chown {owner} /srv/bottleship/compose\nchown -R --from={other} {owner} /srv/bottleship/compose"
                ));
            }
            _ => out.push(words::STACKS_RULE.to_string()),
        }
    }
    if has("unit_control") {
        let names: Vec<String> = unit_names(wanted)
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect();
        out.push(words::UNITS_RULE.replace("NAMES", &names.join(", ")));
    }
    let lists: Vec<&str> = [
        ("disks_change", words::RULE_DISKS),
        ("network_change", words::RULE_NETWORK),
        ("accounts_change", words::RULE_ACCOUNTS),
    ]
    .into_iter()
    .filter(|(word, _)| has(word))
    .map(|(_, list)| list)
    .collect();
    if !lists.is_empty() {
        out.push(words::HOST_RULE.replace("ACTIONS", &lists.join(",\n")));
    }
    // A power taken away here goes from the host's own rules too.
    let had = |word: &str| has_any(&wanted.before, &[word]) && !has(word);
    let mut gone = Vec::new();
    if had("unit_control") {
        gone.push("51-ghostship-services");
    }
    if had("stack_write") && kind == Kind::RootPodman {
        gone.push("52-ghostship-stacks");
    }
    if lists.is_empty()
        && ["disks_change", "network_change", "accounts_change"]
            .into_iter()
            .any(had)
    {
        gone.push("53-ghostship-host");
    }
    for name in gone {
        out.push(format!("rm -f /etc/polkit-1/rules.d/{name}.rules"));
    }
    out.join("\n")
}

/// The commands after the file: what only the host knows (which of
/// [`MAY_BE_THERE`] it has, and the groups' numbers), then start.
fn start(kind: Kind, made: &str, again: bool, disks: &[String]) -> String {
    let (file, run) = match kind {
        // Its file is a command, and asks by itself.
        Kind::Docker => return String::new(),
        Kind::OwnPodman => (OWN_FILE, words::PODMAN_START),
        Kind::RootPodman => (ROOT_FILE, words::ROOTFUL_START),
    };
    let mut out = Vec::new();
    for (path, marks) in MAY_BE_THERE {
        // The bus is there wherever systemd is, and quadlets need systemd.
        if path == BUS || !made.contains(path) {
            continue;
        }
        let gone: Vec<String> = marks
            .iter()
            .map(|mark| format!("-e '\\|{mark}|d'"))
            .collect();
        out.push(format!("[ -e {path} ] || sed -i {} {file}", gone.join(" ")));
    }
    if kind == Kind::RootPodman {
        let named = GROUPS.iter().filter(|(_, name, ..)| made.contains(name));
        out.extend(named.map(|(_, name, number, _)| {
            // Quiet on a host without it: its lines are gone by now.
            let number = number.replace(" | ", " 2>/dev/null | ");
            format!("sed -i \"s/{name}/$({number})/\" {file}")
        }));
    }
    if kind == Kind::OwnPodman {
        // The page only knows the disks Ghostship reports. The host knows all
        // that is mounted: a disk with anything inside loses its line, or
        // Ghostship wouldn't start. The names are plain ones ([`disks_known`]),
        // so the quotes hold them.
        for disk in disks {
            let mark = format!("src={disk},");
            if !made.contains(&mark) {
                continue;
            }
            let mark = mark.replace('.', "\\.");
            let said = words::disks_left_out(std::slice::from_ref(disk));
            out.push(format!(
                "! grep -qF ' {disk}/' /proc/mounts || {{ sed -i '\\|{mark}|d' {file} && echo \"{said}\"; }}"
            ));
        }
    }
    // A start does nothing to one that runs; a new host has none yet.
    out.push(if again {
        run.replace("start ghostship", "restart ghostship")
    } else {
        run.to_string()
    });
    out.join("\n")
}

#[cfg(test)]
#[path = "host_file_tests.rs"]
mod tests;
