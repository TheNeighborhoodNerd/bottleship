use super::*;

fn file(name: &str, text: &str) -> StackFile {
    StackFile {
        name: name.to_string(),
        text: text.to_string(),
    }
}

fn path(value: &str) -> Reach {
    Reach::Path(value.to_string())
}

fn volume(value: &str) -> Reach {
    Reach::Volume(value.to_string())
}

fn container(value: &str) -> Reach {
    Reach::Container(value.to_string())
}

fn found(kind: StackKind, files: &[StackFile]) -> Vec<Reach> {
    let mut found: Vec<Reach> = reaches(kind, "media", files)
        .into_iter()
        .map(|(_, reach)| reach)
        .collect();
    found.sort();
    found
}

fn sorted(mut list: Vec<Reach>) -> Vec<Reach> {
    list.sort();
    list
}

fn one(name: &str, text: &str) -> Vec<Reach> {
    found(StackKind::Quadlet, &[file(name, text)])
}

#[test]
fn a_quadlet_files_folders_and_volumes_are_listed() {
    assert_eq!(
        one(
            "web.container",
            "[Container]\nVolume=/srv/a:/a:ro\nVolume=books:/b\nVolume=/anonymous\n\
             Mount=type=bind,source=/srv/c,destination=/c\nMount=type=volume,src=music,dst=/m\n\
             Mount=type=tmpfs,destination=/t\nMount=type=glob,source=/srv/g/*,destination=/g\n\
             Rootfs=/srv/root:O\nEnvironmentFile=/srv/web.env\n"
        ),
        sorted(vec![
            path("/srv/a"),
            volume("books"),
            path("/srv/c"),
            volume("music"),
            path("/srv/g"),
            path("/srv/root"),
            path("/srv/web.env"),
        ])
    );
}

#[test]
fn what_podman_is_handed_on_the_side_is_listed() {
    for arguments in [
        "-v /srv/a:/a",
        "-v/srv/a:/a",
        "-v=/srv/a:/a",
        "--volume /srv/a:/a",
        "--volume=\"/srv/a:/a\"",
        "--mount type=bind,source=/srv/a,destination=/a",
        "--memory 1g --mount=type=bind,src=/srv/a,dst=/a",
        "--env-file /srv/a",
    ] {
        for key in ["PodmanArgs", "GlobalArgs"] {
            let text = format!("[Container]\n{key}={arguments}\n");
            assert_eq!(one("web.container", &text), [path("/srv/a")], "{text}");
        }
    }
    assert_eq!(
        one(
            "web.container",
            "[Container]\nPodmanArgs=--volumes-from=ghostship:ro\n"
        ),
        [container("ghostship")]
    );
    assert_eq!(
        one(
            "web.container",
            "[Container]\nPodmanArgs=--memory 1g --init\n"
        ),
        []
    );
}

#[test]
fn a_volume_file_names_its_volume_and_its_folder() {
    assert_eq!(
        one(
            "data.volume",
            "[Volume]\nDevice=/srv/a\nType=none\nOptions=bind\n"
        ),
        sorted(vec![path("/srv/a"), volume("systemd-data")])
    );
    assert_eq!(
        one("data.volume", "[Volume]\nVolumeName=ghostship-data\n"),
        [volume("ghostship-data")]
    );
    assert_eq!(
        one(
            "data.volume",
            "[Volume]\nPodmanArgs=--opt device=/srv/a --opt o=bind\n"
        ),
        sorted(vec![path("/srv/a"), volume("systemd-data")])
    );
    assert_eq!(
        one(
            "share.volume",
            "[Volume]\nType=nfs\nDevice=:/export\nOptions=addr=192.0.2.5\n"
        ),
        [volume("systemd-share")]
    );
    assert_eq!(
        one("data.volume", "[Volume]\nVolumeName=\"ghostship-data\"\n"),
        [volume("ghostship-data")]
    );
    // Another stack's `.volume` file is taken to have quadlet's name.
    assert_eq!(
        one("web.container", "[Container]\nVolume=other.volume:/o\n"),
        [volume("systemd-other")]
    );
    let own = [
        file("web.container", "[Container]\nVolume=data.volume:/d\n"),
        file("data.volume", "[Volume]\nVolumeName=media-data\n"),
    ];
    assert_eq!(found(StackKind::Quadlet, &own), [volume("media-data")]);
}

#[test]
fn a_kube_files_yaml_is_read() {
    let files = [
        file("shop.kube", "[Kube]\nYaml=./shop.yaml\n"),
        file(
            "shop.yaml",
            "kind: Pod\nmetadata:\n  name: till\n  annotations:\n    io.podman.annotations.volumes-from/app: ghostship:ro\nspec:\n  volumes:\n  - name: a\n    HostPath:\n      path: /srv/a\n  - name: b\n    persistentVolumeClaim:\n      claimName: books\n",
        ),
    ];
    assert_eq!(
        found(StackKind::Quadlet, &files),
        sorted(vec![
            path("./shop.yaml"),
            path("/srv/a"),
            volume("books"),
            container("ghostship"),
        ])
    );
}

#[test]
fn a_compose_files_folders_and_volumes_are_listed() {
    let compose = file(
        "compose.yaml",
        "services:\n  web:\n    image: x\n    volumes:\n    - /srv/a:/a\n    - ./config:/config\n    - data:/d\n    - outside:/o\n    - /only-inside\n    - type: bind\n      source: /srv/b\n      target: /b\n    volumes_from:\n    - db\n    - container:ghostship:ro\n    env_file:\n    - /srv/web.env\n    - path: ../up.env\nvolumes:\n  data:\n  outside:\n    external: true\n  device:\n    name: real-name\n    driver_opts:\n      type: none\n      o: bind\n      device: /srv/c\nsecrets:\n  key:\n    file: /srv/key\nconfigs:\n  conf:\n    file: ./conf.ini\n",
    );
    assert_eq!(
        found(StackKind::Compose, &[compose]),
        sorted(vec![
            path("/srv/a"),
            path("./config"),
            volume("media_data"),
            volume("outside"),
            path("/srv/b"),
            container("ghostship"),
            path("/srv/web.env"),
            path("../up.env"),
            volume("real-name"),
            path("/srv/c"),
            path("/srv/key"),
            path("./conf.ini"),
        ])
    );
}

#[test]
fn folders_that_hold_an_engines_volumes_are_known_by_name() {
    for holds in [
        "/",
        "/var",
        "/var/lib/",
        "/var/lib/docker",
        "/var/lib/docker/volumes",
        "/var/lib/containers/storage/volumes",
        "/home/sam/.local/share/containers/storage/volumes",
    ] {
        assert!(holds_engine_data(holds), "{holds}");
    }
    for not in [
        "/srv",
        "/var/log",
        "/var/lib/dockerish",
        "/var/lib/docker/containers",
        "/mnt/user/media",
        "data",
        "./var",
    ] {
        assert!(!holds_engine_data(not), "{not}");
    }
}

#[test]
fn only_a_share_that_is_mounted_as_one_is_no_folder_of_this_machines() {
    let lists = |found: &[Reach]| found.iter().any(|reach| matches!(reach, Reach::Path(_)));
    for (lines, listed) in [
        ("Type=cifs\nDevice=//192.0.2.5/share\n", false),
        ("Type=none\nType=cifs\nDevice=//192.0.2.5/share\n", false),
        ("Type=cifs\nDevice=//srv/a\nOptions=bind\n", true),
        ("Type=nfs\nDevice=/srv/a\nOptions=bind\n", true),
        ("Type=nfs\nDevice=/srv/a\nOptions=rbind\n", true),
        ("Type=nfs\nType=none\nDevice=/srv/a\nOptions=bind\n", true),
        ("Type=cifs\nDevice=//srv/a\nPodmanArgs=--opt o=bind\n", true),
        ("Type=none\nDevice=\"/srv/a\"\n", true),
    ] {
        let found = one("data.volume", &format!("[Volume]\n{lines}"));
        assert_eq!(lists(&found), listed, "{lines}");
    }
    for (options, listed) in [
        ("{type: cifs, device: //192.0.2.5/share}", false),
        (
            "{type: nfs, o: 'addr=192.0.2.5,rw', device: ':/export'}",
            false,
        ),
        ("{type: nfs, o: bind, device: /srv/a}", true),
        ("{type: cifs, o: 'ro,rbind', device: //srv/a}", true),
    ] {
        let text = format!("volumes:\n  data:\n    driver_opts: {options}\n");
        let found = found(StackKind::Compose, &[file("compose.yaml", &text)]);
        assert_eq!(lists(&found), listed, "{options}");
    }
}
