use super::*;
use ghostship_proto::own_file::OwnFile;

fn wanted(words: &[&str]) -> Wanted {
    let (allow, _) = words_asked(words);
    Wanted {
        address: "http://192.168.1.10:8585".to_string(),
        allow,
        ..Wanted::default()
    }
}

fn has(text: &str, line: &str) -> bool {
    text.lines().any(|one| one == line)
}

#[test]
fn a_word_brings_what_it_needs_and_unknown_words_are_dropped() {
    let (list, added) = words_asked(&["disks_change", "identify", "x\nImage=evil", "stats"]);
    assert_eq!(added, ["disks_read", "services"]);
    assert_eq!(list.len(), 5, "{list:?}");
    assert!(!list.iter().any(|word| word.contains('\n')));
}

#[test]
fn only_private_ranges_and_plain_services_reach_the_file() {
    assert_eq!(
        subnets_ok("192.168.1.7/24, 10.0.0.0/22").as_deref(),
        Some("192.168.1.0/24,10.0.0.0/22")
    );
    for bad in [
        "",
        "8.8.8.0/24",
        "10.0.0.0/8",
        "192.168.1.0",
        "192.168.1.0/24;id",
    ] {
        assert_eq!(subnets_ok(bad), None, "{bad}");
    }
    assert_eq!(subnet_guess("http://192.168.1.10:8585"), "192.168.1.0/24");
    assert_eq!(subnet_guess("https://example.com"), "");
    assert_eq!(
        units_ok("caddy.service, caddy.service").map(|all| all.len()),
        Some(1)
    );
    for bad in ["ssh.service", "caddy", "a.service\"];evil"] {
        assert_eq!(units_ok(bad), None, "{bad}");
    }
}

/// A paired host with nothing special ticked needs no step but a restart.
#[test]
fn plain_words_need_no_steps_on_the_host() {
    for kind in [Kind::RootPodman, Kind::OwnPodman, Kind::Docker] {
        let made = steps(
            kind,
            &wanted(&["stats", "containers", "console", "disks_read"]),
        );
        // Docker's Ghostship has an account the system bus must know.
        let first = match kind {
            Kind::Docker => words::DOCKER_BUS_USER,
            _ => "",
        };
        assert_eq!(made.prepare, first, "{kind:?}");
        assert!(!made.file.contains("PAIR_CODE"), "{kind:?}");
        assert!(made.file.contains("disks_read"), "{kind:?}");
    }
    let docker = steps(Kind::Docker, &wanted(&["stats", "console"]));
    assert_eq!(docker.prepare, "");
    let root = steps(Kind::RootPodman, &wanted(&["console"]));
    assert!(has(&root.file, "User=0:0"));
    assert!(root.start.ends_with("systemctl restart ghostship"));
}

/// Every file has what the safe look-only words read, ticked or not (#628),
/// and a host without one of those things loses only that thing's lines.
/// What opens more than it shows is never there unasked.
#[test]
fn every_file_has_what_the_hosts_code_can_turn_on() {
    let mut asked = wanted(&["stats"]);
    asked.subnet = "192.168.7.0/24".to_string();
    let root = steps(Kind::RootPodman, &asked);
    let own = steps(Kind::OwnPodman, &asked);
    let docker = steps(Kind::Docker, &asked);
    for file in [&root.file, &own.file] {
        for line in [
            "Volume=/var/log/journal:/journal:ro",
            "Volume=/srv/suricata/log:/suricata:ro",
            "Environment=GHOSTSHIP_ALLOW=stats",
        ] {
            assert!(has(file, line), "{line}\n{file}");
        }
    }
    for file in [&root.file, &own.file, &docker.file] {
        for opens in [
            "Network=",
            "--network",
            "GHOSTSHIP_SUBNET",
            "/run/lldpd",
            "/run/libvirt",
        ] {
            assert!(!file.contains(opens), "{opens}\n{file}");
        }
    }
    assert!(!own.file.contains(BUS), "{}", own.file);
    assert!(docker.file.contains(BUS), "{}", docker.file);
    // Where a root engine gives the bus, AppArmor's limit is off (#683).
    // Rootless Podman confines nothing.
    let bus_line = docker.file.lines().find(|line| line.contains(BUS));
    assert!(
        bus_line.is_some_and(|line| line.contains(words::APPARMOR_DOCKER)),
        "{}",
        docker.file
    );
    assert!(has(&root.file, words::APPARMOR_PODMAN), "{}", root.file);
    assert!(!own.file.contains("apparmor"), "{}", own.file);
    let ticked = steps(Kind::OwnPodman, &wanted(&["stats", "network_read"]));
    assert!(ticked.file.contains(BUS), "{}", ticked.file);
    for word in ["sweep", "services", "hostwatch"] {
        let ticked = steps(Kind::OwnPodman, &wanted(&["stats", word]));
        assert!(has(&ticked.file, "Network=host"), "{word}");
    }
    // What is taken out for a missing path is its own lines and no other.
    let root = steps(Kind::RootPodman, &wanted(&["stats", "lldp", "vms"]));
    for (path, marks) in MAY_BE_THERE {
        let gone: Vec<&str> = root
            .file
            .lines()
            .filter(|line| marks.iter().any(|mark| line.contains(mark)))
            .collect();
        assert!(gone.iter().any(|line| line.contains(path)), "{path}");
        assert!(gone.len() <= 3, "{gone:?}");
        assert!(!gone.iter().any(|line| line.contains("ALLOW")), "{gone:?}");
    }
    for made in [&root, &own] {
        assert!(made.start.contains("[ -e /var/log/journal ] || sed -i"));
    }
    let docker = steps(Kind::Docker, &wanted(&["stats", "lldp"]));
    assert!(docker.file.contains(
        "  $(test -e /run/lldpd.socket && echo \"-v /run/lldpd.socket:/run/lldpd.socket --group-add $(stat -c %g /run/lldpd.socket | sed 's/^0$/65534/')\") \\\n"
    ), "{}", docker.file);
}

#[test]
fn each_word_gets_its_own_lines() {
    let mut asked = wanted(&["sweep", "system_logs", "suricata", "snmp", "vms", "lldp"]);
    asked.subnet = "192.168.7.0/24".to_string();
    let root = steps(Kind::RootPodman, &asked);
    for line in [
        "Network=host",
        "Environment=GHOSTSHIP_SUBNET=192.168.7.0/24",
        "Volume=/var/log/journal:/journal:ro",
        "PodmanArgs=--group-add=JOURNAL_GROUP",
        "Volume=/srv/suricata/log:/suricata:ro",
        "Environment=GHOSTSHIP_SURICATA_EVE=/suricata/eve.json",
        "Volume=/run/libvirt/libvirt-sock-ro:/run/libvirt/libvirt-sock-ro",
        "Volume=/run/lldpd.socket:/run/lldpd.socket",
    ] {
        assert!(has(&root.file, line), "{line}\n{}", root.file);
    }
    // The numbers are filled in on the host, each of them.
    for name in [JOURNAL_GROUP, SURICATA_GROUP, LLDP_GROUP] {
        assert!(root.start.contains(name), "{}", root.start);
    }
    // The bus is in root Podman's file already: twice would not start.
    assert_eq!(root.file.matches("system_bus_socket:").count(), 1);
    let own = steps(Kind::OwnPodman, &asked);
    assert_eq!(own.file.matches("keep-groups").count(), 1);
    assert!(own.prepare.contains("usermod -aG"));
    let docker = steps(Kind::Docker, &asked);
    assert!(
        docker
            .file
            .starts_with("docker rm -f ghostship\ndocker run")
    );
    assert!(docker.file.contains("  --network host \\\n"));
    assert!(
        docker
            .file
            .contains("--group-add $(stat -c %g /var/log/journal | sed 's/^0$/65534/')")
    );
    assert!(docker.file.trim_end().ends_with(words::IMAGE));
}

/// Only the words that need polkit bring a user and a rule, and each rule
/// allows only what was ticked.
#[test]
fn host_steps_only_for_the_words_that_need_them() {
    let mut asked = wanted(&["unit_control", "network_change"]);
    asked.units = vec!["caddy.service".to_string()];
    for kind in [Kind::RootPodman, Kind::Docker] {
        let made = steps(kind, &asked);
        assert!(
            made.prepare
                .contains("var allowedUnits = [\"caddy.service\"];")
        );
        assert!(made.prepare.contains("NetworkManager.network-control"));
        assert!(!made.prepare.contains("udisks2"), "{}", made.prepare);
        assert!(!made.prepare.contains("user-administration"));
        assert!(!made.prepare.contains("52-ghostship-stacks"));
        assert!(made.file.contains("61500:61500"), "{}", made.file);
    }
    let own = steps(Kind::OwnPodman, &asked);
    assert_eq!(own.left_out, ["unit_control", "network_change"]);
    assert!(!own.file.contains("unit_control") && !own.file.contains("network_change"));
    assert!(!own.prepare.contains("polkit"));
}

#[test]
fn stacks_get_the_folder_for_how_ghostship_runs() {
    let asked = wanted(&["stack_write"]);
    let root = steps(Kind::RootPodman, &asked);
    assert!(root.prepare.contains("52-ghostship-stacks.rules"));
    assert!(has(&root.file, "Environment=GHOSTSHIP_STACKS=/stacks"));
    let docker = steps(Kind::Docker, &asked);
    assert!(
        docker
            .file
            .contains("GHOSTSHIP_COMPOSE_STACKS=/srv/bottleship/compose")
    );
    // Compose needs no user of its own.
    assert!(!docker.file.contains("--user"));
    assert!(docker.prepare.contains("chown 65532:65532"));
}

#[test]
fn a_power_taken_away_takes_its_rule_along() {
    let mut asked = wanted(&["disks_read"]);
    asked.before = vec!["disks_change".to_string(), "unit_control".to_string()];
    let made = steps(Kind::RootPodman, &asked);
    assert_eq!(
        made.prepare,
        "rm -f /etc/polkit-1/rules.d/51-ghostship-services.rules\nrm -f /etc/polkit-1/rules.d/53-ghostship-host.rules"
    );
}

/// Docker keeps the data's owner, so a change of user must bring the data
/// along, both ways: Ghostship can't read its own key otherwise.
#[test]
fn docker_data_changes_hands_with_the_user() {
    let data = "\"$(docker volume inspect -f '{{.Mountpoint}}' ghostship-data)\"";
    let mut on = wanted(&["accounts_change", "stack_write"]);
    on.before = vec!["stack_write".to_string()];
    let made = steps(Kind::Docker, &on);
    assert!(has(&made.prepare, &format!("chown -R 61500:61500 {data}")));
    assert!(has(
        &made.prepare,
        "chown -R --from=65532:65532 61500:61500 /srv/bottleship/compose"
    ));

    let mut off = wanted(&["stack_write"]);
    off.before = on.allow.clone();
    let made = steps(Kind::Docker, &off);
    assert!(!made.file.contains("--user"));
    assert!(has(&made.prepare, &format!("chown -R 65532:65532 {data}")));
    assert!(has(
        &made.prepare,
        "chown -R --from=61500:61500 65532:65532 /srv/bottleship/compose"
    ));

    // No change of user, no step for it; Podman's `:U` needs none.
    off.before = vec!["stack_write".to_string()];
    assert!(!steps(Kind::Docker, &off).prepare.contains("docker volume"));
    off.before = on.allow.clone();
    let root = steps(Kind::RootPodman, &off);
    assert!(!root.prepare.contains("docker"), "{}", root.prepare);
    assert!(has(&root.file, "Volume=ghostship-data:/data:U"));
}

/// Every key the host holds is written, whoever's it is; keys Bottleship
/// can't be sure of are never left out without a word.
#[test]
fn the_hosts_passkeys_stay_in_the_file() {
    let mut host = HostPasskeys {
        keys: vec!["pk1:a:one".to_string(), "pk1:a:two".to_string()],
        once: None,
        all: true,
    };
    assert_eq!(
        held_keys(Some(&host)).as_deref(),
        Some("pk1:a:one,pk1:a:two")
    );
    let mut asked = wanted(&["console"]);
    asked.keys = held_keys(Some(&host)).unwrap_or_default();
    for kind in [Kind::RootPodman, Kind::OwnPodman, Kind::Docker] {
        let made = steps(kind, &asked);
        assert!(
            made.file.contains("GHOSTSHIP_PASSKEY=pk1:a:one,pk1:a:two"),
            "{kind:?}"
        );
    }
    host.all = false;
    assert_eq!(held_keys(Some(&host)), None);
    assert_eq!(held_keys(Some(&HostPasskeys::default())), None);
    assert_eq!(held_keys(None), None);
    let none = HostPasskeys {
        all: true,
        ..HostPasskeys::default()
    };
    assert_eq!(held_keys(Some(&none)).as_deref(), Some(""));
}

/// Drive health brings its timer, as root everywhere, and nothing else does.
#[test]
fn drive_health_brings_its_timer() {
    for kind in [Kind::RootPodman, Kind::OwnPodman, Kind::Docker] {
        let made = steps(kind, &wanted(&["stats", "drives"]));
        assert!(made.prepare.contains(words::DRIVES_TIMER), "{kind:?}");
        assert_eq!(
            made.prepare.starts_with("sudo sh <<'ROOT'\n"),
            kind == Kind::OwnPodman
        );
        let without = steps(kind, &wanted(&["stats", "disks"]));
        assert!(!without.prepare.contains("smartctl"), "{kind:?}");
    }
}

/// The rules shown are the guide's own, so the two can't drift apart.
#[test]
fn the_rules_are_the_guides() {
    let guide = include_str!("../../docs/GHOSTSHIP.md");
    assert!(guide.contains(words::STACKS_RULE));
    assert!(guide.contains(words::DRIVES_TIMER));
    for list in [words::RULE_DISKS, words::RULE_NETWORK, words::RULE_ACCOUNTS] {
        assert!(guide.contains(list), "{list}");
    }
}

/// Everything a new host's ticks can ask for says what to do first.
#[test]
fn what_must_be_there_first_is_said() {
    let (all, _) = words_asked(ghostship_proto::ALLOW_WORDS);
    let asked = Wanted {
        allow: all,
        ..Wanted::default()
    };
    assert_eq!(first(&asked).len(), 8);
    assert!(first(&wanted(&["console"])).is_empty());
}

/// Each disk has its own read-only line, with all three options.
#[test]
fn every_disk_is_a_line_of_its_own_and_read_only() {
    const OPTIONS: &str = "ro=true,bind-nonrecursive=true,bind-propagation=private";
    let mut asked = wanted(&["stats", "disks"]);
    asked.disks = disks_known(&["system", "films", "/mnt/films", "/srv/photos"]);
    assert_eq!(asked.disks, ["/mnt/films", "/srv/photos"]);
    assert_eq!(
        disks_with_a_line(&["system", "films", "/mnt/films"]),
        ["films"]
    );
    for kind in [Kind::RootPodman, Kind::OwnPodman] {
        let file = steps(kind, &asked).file;
        for (from, name) in [("/mnt/films", "films"), ("/srv/photos", "photos")] {
            let line = format!("Mount=type=bind,src={from},dst=/disks/{name},{OPTIONS}");
            assert!(has(&file, &line), "{line}");
        }
        for line in file.lines().filter(|line| line.starts_with("Mount=")) {
            assert!(line.contains(",ro=true"), "{line}");
            assert!(
                line.ends_with(OPTIONS) || line.contains("src=/etc/"),
                "{line}"
            );
        }
    }
    let docker = steps(Kind::Docker, &asked).file;
    assert!(has(
        &docker,
        "  --mount type=bind,src=/srv/photos,dst=/disks/photos,readonly,bind-recursive=disabled \\"
    ));
    // Not allowed: no disk is given but the system's.
    asked.allow = vec!["stats".to_string()];
    assert!(!steps(Kind::RootPodman, &asked).file.contains("films"));
}

/// What the page can't know (#624): the host takes out the line of a disk that
/// has something mounted inside, before Ghostship starts.
#[test]
fn an_own_account_checks_each_disk_on_the_host_before_it_starts() {
    let mut asked = wanted(&["disks"]);
    asked.disks = disks_known(&["/mnt/c", "/srv/a.b", "/mnt/d", "/mnt/d/e"]);
    let start = steps(Kind::OwnPodman, &asked).start;
    let lines: Vec<&str> = start.lines().filter(|line| line.contains("src=")).collect();
    assert_eq!(lines.len(), 3, "one for each disk with a line: {start}");
    assert!(lines[0].starts_with(
        "! grep -qF ' /mnt/c/' /proc/mounts || { sed -i '\\|src=/mnt/c,|d' ~/.config/"
    ));
    // A dot is a dot, not any sign.
    assert!(lines[1].contains("'\\|src=/srv/a\\.b,|d'"), "{}", lines[1]);
    assert!(start.find("src=/mnt/c,") < start.find("daemon-reload"));
    assert!(
        !steps(Kind::RootPodman, &asked)
            .start
            .contains("/proc/mounts")
    );
    assert!(steps(Kind::Docker, &asked).start.is_empty());
    asked.allow = vec!["stats".to_string()];
    assert!(
        !steps(Kind::OwnPodman, &asked)
            .start
            .contains("/proc/mounts")
    );
}

/// The names come from the host, so nothing in one can add to its file.
#[test]
fn only_plain_folders_that_stay_become_a_line() {
    for bad in [
        "system",
        "/",
        "/mnt/../etc",
        "/mnt/a,ro=false",
        "/mnt/a\nExec=evil",
        "/mnt/%h",
        "/mnt/my films",
        "/mnt/$(id)",
        "/run/media/sam/stick",
        "/media/stick",
    ] {
        assert!(disks_known(&[bad]).is_empty(), "{bad}");
    }
    // One name for two, and one inside another.
    let mut asked = wanted(&["disks"]);
    asked.disks = disks_known(&[
        "/mnt/a/films",
        "/mnt/b/films",
        "/mnt/b",
        "/mnt/b",
        "/system",
    ]);
    let root = steps(Kind::RootPodman, &asked).file;
    for name in ["mnt-a-films", "mnt-b-films", "b", "disk-system"] {
        let given = format!("dst=/disks/{name},");
        assert_eq!(root.matches(&given).count(), 1, "{name}");
    }
    // The system disk itself is never given whole: three of its files are.
    assert!(!root.contains("dst=/disks/system,") && !root.contains("src=/,"));
    assert!(root.contains("dst=/disks/system/etc/os-release,"));
    let docker = steps(Kind::Docker, &asked).file;
    assert!(!docker.contains("dst=/disks/system,") && !docker.contains("src=/,"));
    assert!(docker.contains("for f in machine-id os-release passwd; do test -e /etc/$f"));
    let own = steps(Kind::OwnPodman, &asked);
    assert!(!own.file.contains("src=/mnt/b,") && own.file.contains("src=/mnt/b/films,"));
    // What is left out is named, and only where it is.
    assert_eq!(own.disks_left_out, ["/mnt/b"]);
    assert!(steps(Kind::RootPodman, &asked).disks_left_out.is_empty());
    assert!(steps(Kind::Docker, &asked).disks_left_out.is_empty());
    asked.allow = vec!["stats".to_string()];
    assert!(steps(Kind::OwnPodman, &asked).disks_left_out.is_empty());
}

/// What the page says to delete for one thing is in the file, and takes all of
/// that thing with it.
#[test]
fn the_page_names_the_lines_of_each_thing() {
    use crate::machines::words;
    let docker = steps(Kind::Docker, &wanted(&["stats"])).file;
    let root = steps(Kind::RootPodman, &wanted(&["stats"])).file;
    for (said, marks, gone) in [
        (
            words::LOOKS_LOGS,
            &["journal", "JOURNAL_GROUP"][..],
            "journal",
        ),
        (
            words::LOOKS_SURICATA,
            &["suricata", "SURICATA_GROUP"],
            "SURICATA",
        ),
    ] {
        for mark in marks {
            assert!(said.contains(mark) && root.contains(mark), "{mark}");
        }
        assert!(docker.contains(marks[0]), "{docker}");
        let left = |file: &str| {
            file.lines()
                .filter(|line| !marks.iter().any(|mark| line.contains(mark)))
                .any(|line| line.contains(gone))
        };
        assert!(!left(&root) && !left(&docker), "{gone}");
    }
    assert!(words::LOOKS_BUS.contains("system_bus_socket"));
}

/// The note names the lines a host can do without if it only gives readings.
/// Held to every file, so a new line can't be forgotten in it.
#[test]
fn without_the_lines_the_note_names_only_readings_are_left() {
    use crate::machines::words;
    for (kind, note) in [
        (Kind::RootPodman, words::READINGS_ONLY_ROOT),
        (Kind::OwnPodman, words::READINGS_ONLY_OWN),
        (Kind::Docker, words::READINGS_ONLY_DOCKER),
    ] {
        let (_, named) = note.split_once(" with ").unwrap_or_default();
        let named: Vec<&str> = named
            .trim_end_matches('.')
            .split(", ")
            .flat_map(|part| part.split(" or "))
            .collect();
        let whole = steps(kind, &wanted(&["stats", "temperatures", "disks"])).file;
        let left = whole
            .lines()
            .filter(|line| !named.iter().any(|name| line.contains(name)))
            .collect::<Vec<_>>()
            .join("\n");
        for name in &named {
            assert!(whole.contains(name), "{kind:?} has no {name}: {whole}");
        }
        for gone in [
            ".sock",
            "bus",
            "SYSTEMD",
            "QUADLETS",
            "--group-add",
            "Wants=",
            "After=",
            "journal",
            "lldpd",
            "libvirt",
            "suricata",
            "_GROUP",
            "keep-groups",
            "apparmor",
            "SUBNET",
            "etwork",
        ] {
            assert!(!left.contains(gone), "{kind:?} keeps {gone}: {left}");
        }
        for kept in [
            "/disks/system",
            "ghostship-data:/data",
            "GHOSTSHIP_BOTTLESHIP",
            "GHOSTSHIP_ALLOW=stats,temperatures,disks",
        ] {
            assert!(left.contains(kept), "{kind:?} lost {kept}: {left}");
        }
    }
}

/// #685: a made-up setup kept by hand. The new file keeps its data folder and
/// auto-update, and names the lines it would drop.
#[test]
fn a_new_file_keeps_what_the_host_has() {
    let old = "[Unit]\nAfter=my-own.target\n[Container]\nImage=ghcr.io/theneighborhoodnerd/ghostship:0.0.3\nVolume=/opt/ghostship/data:/data:U,Z\nAutoUpdate=registry\nEnvironment=GHOSTSHIP_PAIR_CODE=used\n";
    let own = OwnFile {
        data: Some("/opt/ghostship/data".to_string()),
        auto_update: Some("registry".to_string()),
        lines: ghostship_proto::own_file::settings(old),
        ..OwnFile::default()
    };
    let mut asked = wanted(&["stats"]);
    asked.own = Some(own.clone());
    for kind in [Kind::RootPodman, Kind::OwnPodman] {
        let file = steps(kind, &asked).file;
        assert!(has(&file, "Volume=/opt/ghostship/data:/data:U"));
        assert!(!file.contains("ghostship-data"));
        assert!(has(&file, "AutoUpdate=registry"));
        assert_eq!(yours_left_out(&own, &file), ["After=my-own.target"]);
    }
    let docker = steps(Kind::Docker, &asked).file;
    assert!(docker.contains("-v /opt/ghostship/data:/data"));
    assert!(!docker.contains("AutoUpdate"));
}

/// #685: a variable both files set may differ, so it is named; one only the
/// host has is listed.
#[test]
fn variables_the_page_cannot_compare_are_named() {
    let own = OwnFile {
        lines: ghostship_proto::own_file::settings(
            "Environment=GHOSTSHIP_SUBNET=192.168.5.0/24 GHOSTSHIP_OWN=1\n",
        ),
        ..OwnFile::default()
    };
    let file = steps(Kind::RootPodman, &wanted(&["sweep"])).file;
    assert_eq!(yours_to_compare(&own, &file), ["GHOSTSHIP_SUBNET"]);
    assert_eq!(yours_left_out(&own, &file), ["Environment=GHOSTSHIP_OWN=…"]);
}

/// Docker's older spelling is the same line, not one the file leaves out.
#[test]
fn the_older_apparmor_spelling_is_the_same_line() {
    let own = OwnFile {
        unconfined: true,
        lines: ghostship_proto::own_file::settings(
            "PodmanArgs=--security-opt=apparmor:unconfined\n",
        ),
        ..OwnFile::default()
    };
    let mut asked = wanted(&["stats"]);
    asked.own = Some(own.clone());
    let file = steps(Kind::RootPodman, &asked).file;
    assert_eq!(file.matches("apparmor=unconfined").count(), 1, "{file}");
    assert!(yours_left_out(&own, &file).is_empty());
}

/// The line for `/data` is never offered to add back, however it is written.
#[test]
fn the_data_line_is_never_offered_back() {
    let own = OwnFile {
        data: Some("/etc".to_string()),
        lines: ghostship_proto::own_file::settings(
            "Volume=/etc:/data:U\nVolume=/etc:/data/\nMount=type=bind,src=/etc,dst=/data\nMount=type=bind,src=/etc,target=/data/\nVolume=/etc://data\nVolume=/etc:/data/.\nMount=type=bind,src=/etc,dst=/./data/x/..\nVolume=/data\nVolume=/srv/x:%h/../data\nMount=type=bind,src=/etc,dst=%h/../data\n",
        ),
        ..OwnFile::default()
    };
    let file = steps(Kind::RootPodman, &wanted(&["stats"])).file;
    assert!(yours_left_out(&own, &file).is_empty());
    // A specifier further in names no other place than the line says.
    let own = OwnFile {
        lines: ghostship_proto::own_file::settings("Volume=/srv/films:/media/%H\n"),
        ..OwnFile::default()
    };
    assert_eq!(yours_left_out(&own, &file), ["Volume=/srv/films:/media/%H"]);
}

/// #683: where the host has AppArmor's limit off, the new file keeps it off.
#[test]
fn a_new_file_keeps_apparmors_limit_off() {
    let mut asked = wanted(&["stats", "disks_read"]);
    asked.own = Some(OwnFile {
        unconfined: true,
        ..OwnFile::default()
    });
    for (kind, line) in [
        (Kind::RootPodman, words::APPARMOR_PODMAN),
        (Kind::OwnPodman, words::APPARMOR_PODMAN),
        (Kind::Docker, words::APPARMOR_DOCKER),
    ] {
        let file = steps(kind, &asked).file;
        assert_eq!(file.matches(line).count(), 1, "{kind:?}: {file}");
    }
}

#[test]
fn only_a_plain_data_place_goes_into_a_file() {
    let at = |data: &str| OwnFile {
        data: Some(data.to_string()),
        ..OwnFile::default()
    };
    for plain in [
        "ghostship-data",
        "stack_ghostship-data",
        "/opt/ghostship/data",
        "/srv/ghostship",
        "/mnt/tank/ghostship",
        "/mnt/user/appdata/ghostship",
        "/home/sam/ghostship",
        "/var/lib/ghostship",
    ] {
        assert_eq!(data_source(&at(plain)), Some(plain));
    }
    for odd in [
        "",
        "/",
        "a b",
        "/opt/my data",
        "/x:/y",
        "$(id)",
        "a\nb",
        "-v",
        "%h/data",
        "my_volume.1",
        "/opt/data",
        "/opt/ghostship/../x",
        "/etc",
        "/etc/ghostship",
        "/etc/polkit-1/rules.d/50-ghostship.rules",
        "/etc/containers/systemd/ghostship.container",
        "/home/ghostship",
        "/home/ghostship/x",
        "/home/ghostship/.ssh",
        "/lib64/ghostship",
        "/var/ghostship",
        "/var/lib/docker/volumes/ghostship",
        "/opt/ghostship.d",
    ] {
        assert_eq!(data_source(&at(odd)), None, "{odd}");
    }
    let long = ["/opt/ghostship/", &"a".repeat(200)].concat();
    assert_eq!(data_source(&at(&long)), None);
    let mut asked = wanted(&["stats"]);
    asked.own = Some(at("/opt/my data"));
    assert!(
        steps(Kind::RootPodman, &asked)
            .file
            .contains("Volume=ghostship-data:/data:U")
    );
}

#[test]
fn a_paired_host_stays_on_the_tag_it_has() {
    let name = "ghcr.io/theneighborhoodnerd/ghostship";
    let shown = |tag: &str| {
        let line = format!("Image={name}:{tag}");
        let own = OwnFile {
            lines: ghostship_proto::own_file::settings(&line),
            ..OwnFile::default()
        };
        let wanted = Wanted {
            own: Some(own.clone()),
            ..wanted(&["stats"])
        };
        let root = steps(Kind::RootPodman, &wanted).file;
        let docker = steps(Kind::Docker, &wanted).file;
        (line, own, root, docker)
    };
    for tag in ["latest", "nightly"] {
        let (line, own, root, docker) = shown(tag);
        assert!(has(&root, &line), "{root}");
        assert!(
            docker.trim_end().ends_with(&format!("{name}:{tag}")),
            "{docker}"
        );
        assert!(yours_left_out(&own, &root).is_empty());
    }
    // A tag that never moves is replaced, and isn't offered back.
    for tag in ["0.0.3", "nightly-241b54e9"] {
        let (_, own, root, _) = shown(tag);
        assert!(has(&root, &format!("Image={}", words::image())), "{root}");
        assert!(yours_left_out(&own, &root).is_empty());
    }
}
