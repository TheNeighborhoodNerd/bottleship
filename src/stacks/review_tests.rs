#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;

fn file(name: &str, text: &str) -> StackFile {
    StackFile {
        name: name.into(),
        text: text.into(),
    }
}

#[test]
fn diff_marks_and_folds() {
    let old: Vec<String> = (1..=20).map(|n| format!("line {n}")).collect();
    let mut new = old.clone();
    new[9] = "line ten".into();
    let lines = diff(&old.join("\n"), &new.join("\n"));
    assert_eq!(lines[0], Line::Folded(6));
    assert_eq!(lines[1], Line::Same("line 7".into()));
    assert!(lines.contains(&Line::Removed("line 10".into())));
    assert!(lines.contains(&Line::Added("line ten".into())));
    assert_eq!(lines.last(), Some(&Line::Folded(7)));
    // Removed comes before added.
    let removed = lines
        .iter()
        .position(|line| matches!(line, Line::Removed(_)))
        .unwrap();
    let added = lines
        .iter()
        .position(|line| matches!(line, Line::Added(_)))
        .unwrap();
    assert!(removed < added);
}

#[test]
fn a_new_file_is_all_added_and_nothing_changed_is_whole() {
    assert_eq!(
        diff("", "a\nb"),
        [Line::Added("a".into()), Line::Added("b".into())]
    );
    let same = diff("a\nb", "a\nb");
    assert!(same.iter().all(|line| matches!(line, Line::Same(_))));
}

#[test]
fn powers_are_found() {
    let found = powers(&file(
        "web.container",
        "[Container]\nImage=example.com/web:1\nPodmanArgs=--privileged\nNetwork=host\nVolume=/run/podman/podman.sock:/var/run/docker.sock\nVolume=/etc:/host-etc:ro\nAddDevice=/dev/dri\nAddCapability=NET_ADMIN SYS_TIME\n",
    ));
    assert!(found.contains(&Power::Privileged), "{found:?}");
    assert!(found.contains(&Power::HostNetwork), "{found:?}");
    assert!(found.contains(&Power::Socket), "{found:?}");
    assert!(
        found.contains(&Power::SystemFolder("/etc".into())),
        "{found:?}"
    );
    assert!(
        found.contains(&Power::Devices(vec!["/dev/dri".into()])),
        "{found:?}"
    );
    assert!(
        found.contains(&Power::Caps(vec!["NET_ADMIN".into(), "SYS_TIME".into()])),
        "{found:?}"
    );
    let compose = powers(&file(
        "compose.yaml",
        "services:\n  web:\n    image: example.com/web:1\n    privileged: true\n    cap_add: [NET_ADMIN]\n",
    ));
    assert!(compose.contains(&Power::Privileged), "{compose:?}");
    assert!(
        compose.contains(&Power::Caps(vec!["NET_ADMIN".into()])),
        "{compose:?}"
    );
    assert!(
        powers(&file(
            "web.container",
            "[Container]\nImage=example.com/web:1\nVolume=/srv/web:/data\n"
        ))
        .is_empty()
    );
}

#[test]
fn host_pid_and_ipc_are_powers() {
    assert_eq!(
        powers(&file("a.container", "[Container]\nPodmanArgs=--pid=host\n")),
        [Power::HostPid]
    );
    assert_eq!(
        powers(&file("a.container", "[Container]\nPodmanArgs=--ipc=host\n")),
        [Power::HostIpc]
    );
}

#[test]
fn add_selinux_label_appends() {
    assert_eq!(
        add_selinux_label("Volume=/srv/a:/a\n", "/srv/a", false).as_deref(),
        Some("Volume=/srv/a:/a:Z\n")
    );
    assert_eq!(
        add_selinux_label("Volume=/srv/a:/a:ro", "/srv/a", false).as_deref(),
        Some("Volume=/srv/a:/a:ro,Z")
    );
    assert_eq!(
        add_selinux_label("Volume=/srv/a:/a", "/srv/a", true).as_deref(),
        Some("Volume=/srv/a:/a:z")
    );
    assert_eq!(
        add_selinux_label("Volume=/srv/a:/a:ro", "/srv/a", true).as_deref(),
        Some("Volume=/srv/a:/a:ro,z")
    );
    assert_eq!(
        add_selinux_label("Volume=/srv/a:/a:Z", "/srv/a", false),
        None
    );
    assert_eq!(add_selinux_label("Volume=/srv/b:/b", "/srv/a", false), None);
    assert_eq!(
        add_selinux_label("    volumes:\n      - \"./data:/data\"\n", "./data", false).as_deref(),
        Some("    volumes:\n      - \"./data:/data:Z\"\n")
    );
}

#[test]
fn a_shared_folder_is_offered_small_z() {
    let stack = [file(
        "jellyfin.container",
        "[Container]\nImage=example.com/jellyfin:1\nVolume=/srv/media:/media\n",
    )];
    let mounts = vec![
        ("systemd-jellyfin".to_string(), "/srv/media".to_string()),
        ("sonarr".to_string(), "/srv/media/".to_string()),
    ];
    let other = shared_elsewhere("/srv/media", &stack, &mounts);
    assert_eq!(other.as_deref(), Some("sonarr"));
    let text = add_selinux_label(&stack[0].text, "/srv/media", other.is_some()).unwrap();
    assert!(text.contains("Volume=/srv/media:/media:z"), "{text}");
    assert_eq!(shared_elsewhere("/srv/media", &stack, &mounts[..1]), None);
}

#[test]
fn place_from_query_checks_every_part() {
    let query = |pairs: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| *value)
        }
    };
    let good = place_from_query(query(&[
        ("machine", "machine-a"),
        ("kind", "quadlet"),
        ("role", "stacks"),
        ("folder", "0"),
        ("name", "media"),
    ]));
    assert_eq!(good.map(|(_, place)| place.name), Some("media".to_string()));
    for bad in [
        &[
            ("machine", "machine-a"),
            ("kind", "helm"),
            ("role", "stacks"),
            ("folder", "0"),
            ("name", "media"),
        ][..],
        &[
            ("machine", "machine-a"),
            ("kind", "quadlet"),
            ("role", "stacks"),
            ("folder", "9"),
            ("name", "media"),
        ][..],
        &[
            ("machine", "machine-a"),
            ("kind", "quadlet"),
            ("role", "stacks"),
            ("folder", "0"),
            ("name", "../etc"),
        ][..],
        &[
            ("kind", "quadlet"),
            ("role", "stacks"),
            ("folder", "0"),
            ("name", "media"),
        ][..],
    ] {
        let pairs: &'static [(&'static str, &'static str)] =
            Box::leak(bad.to_vec().into_boxed_slice());
        assert!(place_from_query(query(pairs)).is_none(), "{bad:?}");
    }
}

#[test]
fn a_shared_folder_turns_a_private_label_shared() {
    // Fedora 45: a :Z mount relabels the folder for its container alone on
    // each start, shutting out another container that mounts it.
    assert_eq!(
        add_selinux_label("Volume=/srv/a:/a:ro,Z\n", "/srv/a", true).as_deref(),
        Some("Volume=/srv/a:/a:ro,z\n")
    );
    assert_eq!(
        add_selinux_label("Volume=/srv/a:/a:z", "/srv/a", true),
        None
    );
    assert_eq!(
        add_selinux_label("Volume=/srv/a:/a:Z", "/srv/a", false),
        None
    );
}

#[test]
fn private_labels_on_shared_folders_are_found() {
    let web = StackFile {
        name: "web.container".into(),
        text: "[Container]\nImage=example.com/web:1\nVolume=/srv/media/f45:/www:ro,Z\nVolume=/srv/media/own:/own:Z\n".into(),
    };
    let mounts = vec![
        ("systemd-web".to_string(), "/srv/media/f45".to_string()),
        ("systemd-web".to_string(), "/srv/media/own".to_string()),
        ("systemd-two".to_string(), "/srv/media/f45".to_string()),
    ];
    assert_eq!(
        private_but_shared(std::slice::from_ref(&web), &mounts),
        vec![(
            "web.container".to_string(),
            "/srv/media/f45".to_string(),
            "systemd-two".to_string()
        )]
    );
    let shared = StackFile {
        name: "web.container".into(),
        text: "[Container]\nVolume=/srv/media/f45:/www:ro,z\n".into(),
    };
    assert!(private_but_shared(&[shared], &mounts).is_empty());
}

#[test]
fn a_folder_with_podmans_socket_counts_as_the_socket() {
    for source in [
        "/run/podman",
        "/run/podman/",
        "/var/run/podman",
        // A folder it is in.
        "%t",
        "/var/run/",
        "/run/user",
        "/run/user/1000",
        "%t/podman",
        "/run/user/1000/podman",
        "/run/podman/podman.sock",
    ] {
        assert!(is_socket(source), "{source}");
    }
    for source in [
        "/run/podman-other",
        "/run/user/x/podman",
        "/run",
        "/srv/podman",
    ] {
        assert!(!is_socket(source), "{source}");
    }
}

#[test]
fn a_project_known_by_its_containers_is_shown_and_never_changed() {
    let asked = |name: &str| match name {
        "machine" => Some("m1"),
        "kind" | "role" => Some("compose"),
        "folder" => Some("255"),
        "name" => Some("shop"),
        _ => None,
    };
    assert!(place_from_query(asked).is_none());
    let shown = place_to_show(asked).map(|(_, place)| place.folder);
    assert_eq!(shown, Some(CONTAINERS_ONLY));
}

#[test]
fn folders_that_may_hold_ghostships_data_are_said_in_the_review() {
    let files = [file(
        "backup.container",
        "[Container]\nImage=x\nVolume=/:/host:ro\nVolume=/srv/media:/media\n",
    )];
    assert_eq!(
        over_engine_data(StackKind::Quadlet, "backup", &files),
        [("backup.container".to_string(), "/".to_string())]
    );
}
