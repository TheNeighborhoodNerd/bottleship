//! The finished lines that put the backups on another disk (#634), for how
//! this Bottleship runs.

use super::words;

/// The user Bottleship runs as inside its container.
const INSIDE_USER: &str = "65532";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runs {
    /// Rootless Podman, where Bottleship's files belong to that person.
    OwnPodman,
    /// Rootless Podman without the guide's `UserNS` line.
    OwnPodmanUnmapped,
    RootPodman,
    Docker,
    Unknown,
}

/// How this Bottleship runs, and whether SELinux confines it.
pub fn here() -> (Runs, bool) {
    let exists = |path: &str| std::path::Path::new(path).exists();
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    (
        runs(
            exists("/run/.containerenv"),
            exists("/.dockerenv"),
            &read("/proc/self/uid_map"),
        ),
        read("/proc/self/attr/current").contains(":container_t:"),
    )
}

fn runs(podman: bool, docker: bool, uid_map: &str) -> Runs {
    if docker {
        return Runs::Docker;
    }
    if !podman {
        return Runs::Unknown;
    }
    let mut lines = uid_map
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>());
    if lines.clone().any(|line| line == ["0", "0", "4294967295"]) {
        Runs::RootPodman
    } else if lines.any(|line| line == [INSIDE_USER, "0", "1"]) {
        Runs::OwnPodman
    } else {
        Runs::OwnPodmanUnmapped
    }
}

/// A folder that is safe to put in a command and a file as it is.
pub fn usable(folder: &str) -> bool {
    folder.len() <= 200
        && folder.starts_with('/')
        && folder.chars().any(|c| c.is_ascii_alphanumeric())
        && !folder
            .split('/')
            .any(|part| part == ".." || part.starts_with('-'))
        && folder
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
}

#[derive(Debug, PartialEq, Eq)]
pub struct Steps {
    pub make: String,
    /// The file to change, where its place is known.
    pub file: Option<&'static str>,
    pub lines: String,
    pub restart: &'static str,
}

/// What to do for one way of running; `folder` passed [`usable`].
pub fn steps(runs: Runs, selinux: bool, folder: &str) -> Steps {
    let inside = words::INSIDE;
    let label = if selinux { ":z" } else { "" };
    let quadlet =
        format!("Volume={folder}:{inside}{label}\nEnvironment=BOTTLESHIP_BACKUP_DIR={inside}");
    let made_for = |owner: &str| format!("sudo mkdir -p {folder} && sudo chown {owner} {folder}");
    match runs {
        Runs::OwnPodman | Runs::Unknown => Steps {
            make: made_for("$(id -u):$(id -g)"),
            file: Some(words::OWN_FILE),
            lines: quadlet,
            restart: words::OWN_RESTART,
        },
        Runs::OwnPodmanUnmapped => Steps {
            make: format!(
                "{} && podman unshare chown {INSIDE_USER}:{INSIDE_USER} {folder}",
                made_for("$(id -u):$(id -g)")
            ),
            file: Some(words::OWN_FILE),
            lines: quadlet,
            restart: words::OWN_RESTART,
        },
        Runs::RootPodman => Steps {
            make: made_for(&format!("{INSIDE_USER}:{INSIDE_USER}")),
            file: Some(words::ROOT_FILE),
            lines: quadlet,
            restart: words::ROOT_RESTART,
        },
        Runs::Docker => Steps {
            make: made_for(&format!("{INSIDE_USER}:{INSIDE_USER}")),
            file: None,
            lines: format!(
                "    volumes:\n      - {folder}:{inside}{label}\n    environment:\n      BOTTLESHIP_BACKUP_DIR: {inside}"
            ),
            restart: words::DOCKER_UP,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_it_runs_is_read_from_the_container() {
        let own = "0 1 65532\n65532 0 1\n65533 65533 4\n";
        let plain = "0 1000 1\n1 524288 65536\n";
        let root = "         0          0 4294967295\n";
        assert_eq!(runs(true, false, own), Runs::OwnPodman);
        assert_eq!(runs(true, false, plain), Runs::OwnPodmanUnmapped);
        assert_eq!(runs(true, false, root), Runs::RootPodman);
        assert_eq!(runs(false, true, root), Runs::Docker);
        assert_eq!(runs(false, false, root), Runs::Unknown);
    }

    #[test]
    fn only_a_plain_path_goes_into_the_lines() {
        assert!(usable("/mnt/usb/bottleship-backups"));
        for bad in [
            "",
            "/",
            "mnt/usb",
            "/mnt/../etc",
            "/mnt/a b",
            "/mnt/a;reboot",
            "/mnt/$(id)",
            "/mnt/a:/b",
            "/mnt/a\nb",
            "/mnt/-rf",
        ] {
            assert!(!usable(bad), "{bad:?}");
        }
    }

    #[test]
    fn each_way_gets_its_own_owner_and_file() {
        let own = steps(Runs::OwnPodman, true, "/mnt/b");
        assert!(
            own.lines.starts_with("Volume=/mnt/b:/backups:z\n"),
            "{own:?}"
        );
        assert!(!own.make.contains(INSIDE_USER) && own.restart.contains("--user"));
        assert!(
            steps(Runs::OwnPodmanUnmapped, false, "/mnt/b")
                .make
                .contains("unshare")
        );
        assert_eq!(
            steps(Runs::RootPodman, false, "/mnt/b").file,
            Some(words::ROOT_FILE)
        );
        let docker = steps(Runs::Docker, false, "/mnt/b");
        assert!(
            docker.make.contains("65532:65532") && docker.lines.contains("- /mnt/b:/backups\n")
        );
    }
}
