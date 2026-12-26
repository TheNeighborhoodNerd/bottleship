//! What this host's Ghostship was started with (#685), so that a new file
//! from Bottleship can keep it: where its data is, whether Podman updates it,
//! and the lines of its own file. Asked only when an admin opens the page
//! with the file.

use serde::{Deserialize, Serialize};

/// In a Hello: it answers [`OwnFileRequest`].
pub const FEATURE_OWN_FILE: &str = "own_file";

/// The most lines of a file passed on, and the longest of one.
pub const MAX_LINES: usize = 100;
pub const MAX_LINE: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnFileRequest {
    pub id: u64,
    pub at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnFile {
    /// What is mounted at `/data`: a volume's name, or a folder's path. None:
    /// the engine wouldn't say.
    pub data: Option<String>,
    /// How Podman updates its image by itself (`AutoUpdate=`), if it does.
    pub auto_update: Option<String>,
    /// AppArmor's limit is off on it (#683): a new file must not put it back.
    pub unconfined: bool,
    /// The settings in its quadlet file, as [`settings`] leaves them. Empty:
    /// it has no file, or can't read it.
    pub lines: Vec<String>,
}

/// The `Key=value` lines of a quadlet file, without comments and section
/// names. A value leaves the host only where it is known to be plain (see
/// [`plain`]), or the line is one Bottleship's own files write. An
/// `Environment` line becomes one line a variable, with its name alone.
#[must_use]
pub fn settings(text: &str) -> Vec<String> {
    whole_lines(text)
        .iter()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        // A key is one word: anything else isn't a setting.
        .filter(|(key, _)| !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric()))
        .flat_map(|(key, value)| match key {
            "Environment" => variables(value)
                .into_iter()
                .map(|variable| line(key, &variable))
                .collect(),
            _ if plain(key, value) || ours(key, value) => vec![line(key, value)],
            _ => vec![line(key, "…")],
        })
        .take(MAX_LINES)
        .collect()
}

/// Whether a security option takes AppArmor's limit off, in either spelling
/// (`apparmor:unconfined` is Docker's older one).
#[must_use]
pub fn takes_apparmor_off(option: &str) -> bool {
    ["apparmor=unconfined", "apparmor:unconfined"]
        .iter()
        .any(|spelled| option.contains(spelled))
}

/// Whether the file itself takes AppArmor's limit off.
#[must_use]
pub fn unconfined(text: &str) -> bool {
    whole_lines(text).iter().any(|line| {
        line.split_once('=')
            .is_some_and(|(key, value)| key.trim() == "PodmanArgs" && takes_apparmor_off(value))
    })
}

/// The lines without comments. A line carried on with `\` is one line first,
/// so its end can't slip past.
fn whole_lines(text: &str) -> Vec<String> {
    let mut joined: Vec<String> = Vec::new();
    let mut carried = String::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(more) = line.strip_suffix('\\') {
            carried.push_str(more);
            continue;
        }
        carried.push_str(line);
        joined.push(std::mem::take(&mut carried));
    }
    joined.push(carried);
    joined
}

/// Whether `value` is known to be plain for its key: a name, a path, a time
/// or a switch, in a shape that has no room for an option string (which can
/// hold a password).
fn plain(key: &str, value: &str) -> bool {
    let of = |text: &str, more: &str| {
        text.chars()
            .all(|c| c.is_ascii_alphanumeric() || " _.-".contains(c) || more.contains(c))
    };
    let only = |more: &str| of(value, more);
    match key {
        "After" | "Before" | "Wants" | "Requires" | "WantedBy" | "RequiredBy" => only("@:\\%"),
        "Image" => {
            only("/:")
                || value.split_once("@sha256:").is_some_and(|(name, digest)| {
                    of(name, "/:") && digest.chars().all(|c| c.is_ascii_hexdigit())
                })
        }
        // An `@` only in a path: elsewhere it could follow a password.
        "Volume" => only("/:,%+~@") && (value.starts_with(['/', '%']) || !value.contains('@')),
        "Mount" => plain_mount(value),
        "PublishPort" => only(":/[]"),
        "User" | "UserNS" => only(":%"),
        "AutoUpdate"
        | "Pull"
        | "ContainerName"
        | "ReadOnly"
        | "DropCapability"
        | "AddCapability"
        | "NoNewPrivileges"
        | "SecurityLabelDisable"
        | "Group"
        | "Network"
        | "HealthInterval"
        | "HealthStartPeriod"
        | "HealthTimeout"
        | "HealthRetries"
        | "Restart"
        | "RestartSec"
        | "TimeoutStartSec" => only(""),
        _ => false,
    }
}

/// The parts of a `Mount=` that hold no option string.
const MOUNT_PARTS: [&str; 21] = [
    "type",
    "src",
    "source",
    "dst",
    "destination",
    "target",
    "ro",
    "readonly",
    "rw",
    "bind-nonrecursive",
    "bind-propagation",
    "bind-recursive",
    "relabel",
    "z",
    "Z",
    "U",
    "chown",
    "notmpcopyup",
    "tmpcopyup",
    "tmpfs-size",
    "tmpfs-mode",
];

/// Whether every part of a `Mount=` is one of [`MOUNT_PARTS`].
fn plain_mount(value: &str) -> bool {
    value.split(',').all(|part| {
        let (name, said) = part.split_once('=').unwrap_or((part, ""));
        MOUNT_PARTS.contains(&name)
            && said
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || " _.-/:%+~".contains(c))
    })
}

/// The variables an `Environment` value sets, as `NAME=…`, split at spaces
/// outside quotes as systemd does. A word that isn't `NAME=value` gives none
/// of its text.
fn variables(value: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => word.extend(chars.next()),
            '"' | '\'' if quote.is_none() => quote = Some(c),
            c if quote == Some(c) => quote = None,
            c if c.is_whitespace() && quote.is_none() => words.push(std::mem::take(&mut word)),
            c => word.push(c),
        }
    }
    words.push(word);
    words
        .iter()
        .filter(|word| !word.is_empty())
        .map(|word| match word.split_once('=') {
            Some((name, _))
                if !name.is_empty()
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
            {
                format!("{name}=…")
            }
            _ => "…".to_string(),
        })
        .collect()
}

/// The other lines Bottleship's own files write, and no looser form of them.
fn ours(key: &str, value: &str) -> bool {
    match key {
        "Description" => value == "Ghostship",
        "HealthCmd" => value == r#"["/usr/local/bin/ghostship","healthcheck"]"#,
        "PodmanArgs" => {
            value == "--security-opt=apparmor=unconfined"
                || value == "--security-opt=apparmor:unconfined"
                || value.strip_prefix("--group-add=").is_some_and(|group| {
                    !group.is_empty()
                        && group
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
                })
        }
        _ => false,
    }
}

fn line(key: &str, value: &str) -> String {
    let line: String = [key, "=", value]
        .concat()
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    line.chars().take(MAX_LINE).collect()
}

/// A reply as Bottleship keeps it, whatever the host sent.
#[must_use]
pub fn clean(file: &OwnFile) -> OwnFile {
    let plain = |text: &str| -> String {
        text.chars()
            .filter(|c| !c.is_control())
            .take(MAX_LINE)
            .collect()
    };
    OwnFile {
        data: file.data.as_deref().map(plain),
        auto_update: file.auto_update.as_deref().map(plain),
        unconfined: file.unconfined,
        // Read again as settings: a host that says more than one may see is
        // left with "…".
        lines: file
            .lines
            .iter()
            .take(MAX_LINES)
            .flat_map(|line| settings(&plain(line)))
            .take(MAX_LINES)
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_settings_are_kept_and_its_secrets_are_not() {
        let text = "# mine\n[Unit]\nAfter=network-online.target\n\n[Container]\nVolume=/opt/g:/data:U,Z\nEnvironment=GHOSTSHIP_SNMP=core=192.168.1.2@hidden-one\nEnvironment=\"A=hidden-two\" B=hidden-three\nPodmanArgs=--env TOKEN=hidden-four\nPodmanArgs=--group-add=keep-groups\nEnvironment=C=start \\\n  hidden-five\nLabel=token=hidden-six\nPodmanArgs=--secret hidden-seven\nPodmanArgs=--group-add=video --password hidden-eight\nHealthCmd=[\"/usr/local/bin/ghostship\",\"healthcheck\"]\nHealthCmd=curl -u a:hidden-nine\nMount=type=volume,dst=/x,volume-opt=o=username=u,password=hidden-ten\nMount=type=bind,src=/etc/passwd,dst=/disks/system/etc/passwd,ro=true\nImage=u:hidden-fourteen@host/x@sha256:ab12\nDescription=key hidden-eleven\nVolume=u:hidden-twelve@server:/x\nNetwork=pasta:--hidden-thirteen\n";
        let lines = settings(text);
        assert_eq!(
            lines,
            [
                "After=network-online.target",
                "Volume=/opt/g:/data:U,Z",
                "Environment=GHOSTSHIP_SNMP=…",
                "Environment=A=…",
                "Environment=B=…",
                "PodmanArgs=…",
                "PodmanArgs=--group-add=keep-groups",
                "Environment=C=…",
                "Environment=…",
                "Label=…",
                "PodmanArgs=…",
                "PodmanArgs=…",
                r#"HealthCmd=["/usr/local/bin/ghostship","healthcheck"]"#,
                "HealthCmd=…",
                "Mount=…",
                "Mount=type=bind,src=/etc/passwd,dst=/disks/system/etc/passwd,ro=true",
                "Image=…",
                "Description=…",
                "Volume=…",
                "Network=…",
            ]
        );
        assert!(!lines.join("\n").contains("hidden"));
        assert!(!unconfined(text));
        assert!(unconfined(
            "PodmanArgs=--security-opt apparmor:unconfined\n"
        ));
        assert!(unconfined(
            "PodmanArgs=--security-opt=apparmor=unconfined\n"
        ));
    }

    #[test]
    fn a_reply_is_read_again_as_settings() {
        let said = |lines: &[&str]| {
            clean(&OwnFile {
                lines: lines.iter().map(|line| (*line).to_string()).collect(),
                ..OwnFile::default()
            })
            .lines
        };
        let honest = settings(
            "Volume=/opt/g:/data:U\nEnvironment=A=1\nLabel=x=y\nPodmanArgs=--group-add=keep-groups\n",
        );
        let again: Vec<&str> = honest.iter().map(String::as_str).collect();
        assert_eq!(said(&again), honest);
        assert_eq!(
            said(&["PodmanArgs=--privileged", "Image=a b;c", "no setting"]),
            ["PodmanArgs=…", "Image=…"]
        );
    }
}
