//! What kind of machine this is, said once in the hello: its distribution,
//! processor and threads. Read from the host's own files (through the root
//! folder in a container), never run as a command.

use std::path::Path;

use ghostship_proto::HostDetails;

/// The longest a name from a file is kept.
const LONGEST: usize = 80;

/// The details from the host's `os-release` and the kernel's `cpuinfo`.
pub fn read(system_root: &Path, proc_dir: &Path) -> HostDetails {
    let release = std::fs::read_to_string(system_root.join("etc/os-release"))
        .or_else(|_| std::fs::read_to_string(system_root.join("usr/lib/os-release")))
        .unwrap_or_default();
    let cpuinfo = std::fs::read_to_string(proc_dir.join("cpuinfo")).unwrap_or_default();
    parse(&release, &cpuinfo)
}

/// The pure part of [`read`]. A processor's model comes from `model name`
/// (x86), else `Model` or `Hardware` (many ARM boards); threads are the
/// `processor` entries; sockets the distinct `physical id`s (1 when it
/// says none but there are threads).
pub fn parse(os_release: &str, cpuinfo: &str) -> HostDetails {
    let os_name = os_release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map(|value| value.trim().trim_matches(['"', '\'']).to_string())
        .unwrap_or_default();
    let field = |wanted: &str| {
        cpuinfo.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == wanted)
                .then(|| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })
    };
    let cpu_model = field("model name")
        .or_else(|| field("Model"))
        .or_else(|| field("Hardware"))
        .unwrap_or_default();
    let threads = cpuinfo
        .lines()
        .filter(|line| {
            line.split(':')
                .next()
                .is_some_and(|key| key.trim() == "processor")
        })
        .count();
    let mut packages: Vec<&str> = cpuinfo
        .lines()
        .filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == "physical id").then_some(value.trim())
        })
        .collect();
    packages.sort_unstable();
    packages.dedup();
    let sockets = if packages.is_empty() {
        u32::from(threads > 0)
    } else {
        u32::try_from(packages.len()).unwrap_or(u32::MAX)
    };
    let tidy = |text: String| {
        text.chars()
            .filter(|c| !c.is_control())
            .take(LONGEST)
            .collect()
    };
    HostDetails {
        os_name: tidy(os_name),
        cpu_model: tidy(cpu_model),
        sockets,
        threads: u32::try_from(threads).unwrap_or(u32::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_x86_host_gives_its_distribution_processor_and_threads() {
        let cpuinfo = "processor\t: 0\nmodel name\t: AMD Ryzen 7 5800X 8-Core Processor\nphysical id\t: 0\n\nprocessor\t: 1\nmodel name\t: AMD Ryzen 7 5800X 8-Core Processor\nphysical id\t: 0\n";
        let details = parse(
            "NAME=\"Debian GNU/Linux\"\nPRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\n",
            cpuinfo,
        );
        assert_eq!(details.os_name, "Debian GNU/Linux 13 (trixie)");
        assert_eq!(details.cpu_model, "AMD Ryzen 7 5800X 8-Core Processor");
        assert_eq!((details.sockets, details.threads), (1, 2));
    }

    #[test]
    fn two_packages_are_two_sockets_and_an_arm_board_uses_its_model() {
        let two = "processor : 0\nphysical id : 0\nprocessor : 1\nphysical id : 1\n";
        assert_eq!(parse("", two).sockets, 2);
        let pi = "processor : 0\nprocessor : 1\nModel : Raspberry Pi 4 Model B Rev 1.1\n";
        let details = parse("", pi);
        assert_eq!(details.cpu_model, "Raspberry Pi 4 Model B Rev 1.1");
        assert_eq!((details.sockets, details.threads), (1, 2));
        assert_eq!(parse("", ""), HostDetails::default());
    }
}
