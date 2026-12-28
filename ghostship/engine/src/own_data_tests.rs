#![allow(clippy::unwrap_used)]
use bollard::models::MountPoint;

use super::*;

const ID: &str = "0123456789abcdef0123456789abcdef";

fn mount(typ: &str, name: &str, source: &str, destination: &str) -> MountPoint {
    MountPoint {
        typ: Some(typ.to_string()),
        name: (!name.is_empty()).then(|| name.to_string()),
        source: Some(source.to_string()),
        destination: Some(destination.to_string()),
        ..MountPoint::default()
    }
}

/// Ghostship in a container, as the engine shows it.
fn ghostship(mounts: Vec<MountPoint>) -> OwnData {
    let found = ContainerInspectResponse {
        id: Some(ID.to_string()),
        name: Some("/ghostship".to_string()),
        mounts: Some(mounts),
        ..ContainerInspectResponse::default()
    };
    OwnData::inside(&found, Path::new("/data"))
}

fn folder(source: &str) -> OwnData {
    ghostship(vec![mount("bind", "", source, "/data")])
}

fn volume() -> OwnData {
    ghostship(vec![mount(
        "volume",
        "ghostship-data",
        "/var/lib/docker/volumes/ghostship-data/_data",
        "/data",
    )])
}

fn path(own: &OwnData, path: &str, powers: bool) -> Option<String> {
    own.refusal(&Reach::Path(path.to_string()), powers)
}

#[test]
fn the_data_folder_and_what_is_in_it_are_never_given() {
    let own = folder("/srv/ghost");
    for powers in [false, true] {
        for taken in [
            "/srv/ghost",
            "/srv/ghost/",
            "/srv/ghost/key",
            "/srv/x/../ghost",
            "/srv/./ghost",
        ] {
            let why = path(&own, taken, powers).unwrap();
            assert!(why.contains("own data folder"), "{why}");
        }
        // A neighbour that starts the same, and what is beside it.
        for free in ["/srv/ghostship2", "/srv/ghos", "/srv/media", "/data"] {
            assert_eq!(path(&own, free, powers), None, "{free}");
        }
    }
}

#[test]
fn a_folder_above_it_needs_stack_powers() {
    let own = folder("/srv/ghost");
    for above in ["/", "/srv", "/srv/"] {
        let why = path(&own, above, false).unwrap();
        assert!(why.contains("stack_powers"), "{why}");
        assert_eq!(path(&own, above, true), None, "{above}");
    }
}

#[test]
fn a_volume_and_its_folders_are_ghostships() {
    let own = volume();
    let named = |name: &str| own.refusal(&Reach::Volume(name.to_string()), true);
    assert!(named("ghostship-data").is_some());
    assert_eq!(named("ghostship-data2"), None);
    assert_eq!(named("books"), None);
    for taken in [
        "/var/lib/docker/volumes/ghostship-data",
        "/var/lib/docker/volumes/ghostship-data/_data",
    ] {
        assert!(path(&own, taken, true).is_some(), "{taken}");
    }
    // What backup and monitoring stacks mount, with `stack_powers` only.
    for above in ["/", "/var/lib/docker", "/var/lib/docker/volumes"] {
        assert_eq!(path(&own, above, true), None, "{above}");
        assert!(path(&own, above, false).is_some(), "{above}");
    }
    assert_eq!(
        path(&own, "/var/lib/docker/volumes/books/_data", false),
        None
    );
}

#[test]
fn unraids_names_for_one_folder_are_one() {
    let own = folder("/mnt/user/appdata/ghostship");
    for taken in [
        "/mnt/user/appdata/ghostship",
        "/mnt/cache/appdata/ghostship",
        "/mnt/disk12/appdata/ghostship/key",
    ] {
        assert!(path(&own, taken, true).is_some(), "{taken}");
    }
    for free in [
        "/mnt/user/appdata/jellyfin",
        "/mnt/user/media",
        "/mnt/disk1/media",
        "/mnt/remotes/appdata/ghostship",
    ] {
        assert_eq!(path(&own, free, false), None, "{free}");
    }
    assert_eq!(path(&own, "/mnt/user/appdata", true), None);
    assert!(path(&own, "/mnt/cache/appdata", false).is_some());
}

#[test]
fn ghostship_itself_is_borrowed_from_by_nothing() {
    let own = volume();
    for name in ["ghostship", ID, &ID[..12]] {
        let asked = Reach::Container(name.to_string());
        assert!(own.refusal(&asked, true).is_some(), "{name}");
    }
    assert_eq!(own.refusal(&Reach::Container("web".into()), true), None);
}

#[test]
fn a_ghostship_that_cant_find_itself_gives_no_folder_or_volume() {
    let own = OwnData {
        unknown: true,
        ..OwnData::default()
    };
    for reach in [
        Reach::Path("/srv/media".into()),
        Reach::Volume("books".into()),
        Reach::Container("web".into()),
    ] {
        let why = own.refusal(&reach, true).unwrap();
        assert!(why.contains("can't tell"), "{why}");
    }
    // A stack without either goes on.
    let files = [StackFile {
        name: "web.container".into(),
        text: "[Container]\nImage=x\nPublishPort=80:80\n".into(),
    }];
    assert_eq!(
        own.stack_refusal(StackKind::Quadlet, "web", &files, None, true),
        None
    );
}

#[test]
fn a_link_to_it_is_followed_where_ghostship_can_see() {
    let temp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(temp.path()).unwrap();
    let data = root.join("ghost");
    let media = root.join("media");
    std::fs::create_dir_all(data.join("sub")).unwrap();
    std::fs::create_dir_all(&media).unwrap();
    std::os::unix::fs::symlink(&data, media.join("direct")).unwrap();
    std::os::unix::fs::symlink("../ghost", media.join("relative")).unwrap();
    std::os::unix::fs::symlink(&root, media.join("above")).unwrap();
    let own = OwnData::outside(&data);
    let asked = |name: &str| media.join(name).to_string_lossy().into_owned();
    for link in ["direct", "relative", "direct/sub", "above/ghost/new"] {
        assert!(path(&own, &asked(link), true).is_some(), "{link}");
    }
    assert_eq!(path(&own, &asked("above"), true), None);
    assert!(path(&own, &asked("above"), false).is_some());
    assert_eq!(path(&own, &asked("films"), false), None);
}

#[test]
fn a_stacks_files_are_judged_with_its_own_folder() {
    let own = folder("/srv/ghost");
    let compose = |text: &str| {
        [StackFile {
            name: "compose.yaml".into(),
            text: text.to_string(),
        }]
    };
    let judged = |files: &[StackFile]| {
        own.stack_refusal(
            StackKind::Compose,
            "books",
            files,
            Some(Path::new("/srv/compose/books")),
            true,
        )
    };
    let climbs = compose("services:\n  a:\n    volumes:\n    - ../../ghost:/d\n");
    let why = judged(&climbs).unwrap();
    assert!(why.starts_with("compose.yaml: "), "{why}");
    let own_folder = compose("services:\n  a:\n    volumes:\n    - ./config:/config\n");
    assert_eq!(judged(&own_folder), None);
}

/// Setups people have, on a machine that keeps Ghostship's data in a volume
/// or in a folder: each passes as it is (the ones that mount the whole
/// machine or the volumes' folder with `stack_powers`, which writing a stack
/// needs anyway).
#[test]
fn ordinary_setups_pass() {
    let volume = volume();
    let unraid = folder("/mnt/user/appdata/ghostship");
    let compose = [StackFile {
        name: "compose.yaml".into(),
        text: "services:\n  app:\n    image: x\n    volumes:\n    - data:/data\n    - /data/media:/media\n    - /srv/appdata/app:/config\n    - ./extra:/extra:ro\n    env_file: app.env\n  backup:\n    image: y\n    volumes:\n    - data:/source:ro\n    - /var/lib/docker/volumes:/volumes:ro\n    - /:/host:ro\n  monitor:\n    image: z\n    volumes:\n    - /var/run/docker.sock:/var/run/docker.sock\n    - /sys:/sys:ro\n    - /proc:/host/proc:ro\n    - /var/lib/docker:/var/lib/docker:ro\n  unraid:\n    image: u\n    volumes:\n    - /mnt/user/appdata/app:/config\n    - /mnt/user/media:/media\n    - /mnt/user/appdata:/appdata\nvolumes:\n  data:\n".into(),
    }];
    // podman-compose converted: one file for each service and volume.
    let quadlet = [
        StackFile {
            name: "db.container".into(),
            text: "[Container]\nImage=x\nVolume=media-data.volume:/var/lib/db\nVolume=%h/app:/app\nEnvironmentFile=./media.env\n".into(),
        },
        StackFile {
            name: "media-data.volume".into(),
            text: "[Volume]\nVolumeName=media_data\n".into(),
        },
    ];
    for own in [&volume, &unraid] {
        for (kind, files) in [
            (StackKind::Compose, &compose[..]),
            (StackKind::Quadlet, &quadlet[..]),
        ] {
            assert_eq!(
                own.stack_refusal(
                    kind,
                    "media",
                    files,
                    Some(Path::new("/srv/compose/media")),
                    true
                ),
                None
            );
        }
    }
}

#[test]
fn a_bind_root_over_the_data_is_told_of() {
    let own = folder("/mnt/user/appdata/ghostship");
    let roots = ["/mnt/user".to_string(), "/srv/media".to_string()];
    assert_eq!(own.roots_over_data(&roots), [&roots[0]]);
    assert!(OwnData::default().roots_over_data(&roots).is_empty());
}

#[test]
fn dots_that_climb_past_the_top_stay_there() {
    let own = folder("/srv/ghost");
    for taken in ["/../srv/ghost", "/a/../../../srv/ghost/key"] {
        assert!(path(&own, taken, true).is_some(), "{taken}");
    }
    // A quadlet stack's folder isn't known: a relative path that climbs out
    // of it is read from the top.
    let files = |volume: &str| {
        [StackFile {
            name: "web.container".into(),
            text: format!("[Container]\nImage=x\nVolume={volume}:/d\n"),
        }]
    };
    let judged =
        |volume: &str| own.stack_refusal(StackKind::Quadlet, "web", &files(volume), None, true);
    assert!(judged("../../../../../srv/ghost").is_some());
    for free in ["./data", "./a/../data", "../shared", "../../../../../.."] {
        assert_eq!(judged(free), None, "{free}");
    }
}

/// Media in `/data`, a bind root of that name: inside Ghostship `/data` is
/// its own data folder, which says nothing of the machine's `/data`.
#[test]
fn a_folder_named_like_ghostships_own_is_not_ghostships() {
    let temp = tempfile::tempdir().unwrap();
    let data = std::fs::canonicalize(temp.path()).unwrap();
    std::fs::create_dir_all(data.join("media/films")).unwrap();
    let at = data.to_string_lossy().into_owned();
    for (typ, name, source) in [
        (
            "volume",
            "ghostship-data",
            "/var/lib/docker/volumes/ghostship-data/_data",
        ),
        ("bind", "", "/srv/ghost"),
    ] {
        let found = ContainerInspectResponse {
            id: Some(ID.to_string()),
            mounts: Some(vec![mount(typ, name, source, &at)]),
            ..ContainerInspectResponse::default()
        };
        let own = OwnData::inside(&found, &data);
        // Jellyfin with its media in there.
        for free in [
            format!("{at}/media"),
            format!("{at}/media/films"),
            at.clone(),
        ] {
            assert_eq!(path(&own, &free, true), None, "{typ}: {free}");
        }
        assert!(
            own.roots_over_data(std::slice::from_ref(&at)).is_empty(),
            "{typ}"
        );
    }
}

/// A link is followed only in a folder mounted at the machine's own path.
#[test]
fn a_link_is_followed_in_a_folder_at_the_same_path() {
    let temp = tempfile::tempdir().unwrap();
    let media = std::fs::canonicalize(temp.path()).unwrap();
    std::os::unix::fs::symlink("/srv/ghost", media.join("out")).unwrap();
    let at = media.to_string_lossy().into_owned();
    let asked = format!("{at}/out");
    for (source, seen) in [(at.as_str(), true), ("/srv/elsewhere", false)] {
        let own = ghostship(vec![
            mount("bind", "", "/srv/ghost", "/data"),
            mount("bind", "", source, &at),
        ]);
        assert_eq!(path(&own, &asked, true).is_some(), seen, "{source}");
    }
}

#[test]
fn a_new_volume_of_the_data_folder_is_refused_however_it_is_written() {
    let own = folder("/srv/ghost");
    for device in ["/srv/ghost", "//srv/ghost", "/srv//ghost/key"] {
        for powers in [false, true] {
            let why = own.device_refusal([device].into_iter(), powers);
            assert!(why.is_some(), "{device}");
        }
    }
    for device in [":/srv/ghost", "192.0.2.5:/srv/ghost", "tmpfs", "/srv/media"] {
        let why = own.device_refusal([device].into_iter(), false);
        assert_eq!(why, None, "{device}");
    }
}

#[test]
fn a_data_volume_made_of_a_folder_keeps_that_folder_too() {
    let made = |options: &[(&str, &str)]| {
        let mut own = volume();
        let options = options
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        own.made_with(&options);
        own
    };
    let bound = made(&[("type", "none"), ("o", "bind"), ("device", "//srv/ghost")]);
    assert!(path(&bound, "/srv/ghost", true).is_some());
    assert!(path(&bound, "/srv", false).is_some());
    assert_eq!(path(&bound, "/srv", true), None);
    // A share is on another machine, and a volume of the engine's own.
    for share in [
        made(&[("type", "cifs"), ("device", "//srv/ghost")]),
        made(&[("type", "nfs"), ("device", ":/srv/ghost")]),
        made(&[]),
    ] {
        assert_eq!(path(&share, "/srv/ghost", false), None);
    }
}

/// An engine where Ghostship's data is on a volume, whose inspect answers
/// `status` and `body`.
fn engine_with_data_volume(folder: &Path, status: &'static str, body: &'static str) -> Docker {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let socket = folder.join("engine.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = vec![0; 4096];
            let read = stream.read(&mut request).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..read]);
            let (status, body) = if request.contains("/volumes/") {
                (status, body.to_string())
            } else {
                let found = format!(
                    r#"{{"Id":"{ID}","Mounts":[{{"Type":"volume","Name":"ghostship-data","Source":"/var/lib/docker/volumes/ghostship-data/_data","Destination":"/data"}}]}}"#
                );
                ("200 OK", found)
            };
            let answer = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n\
                 connection: close\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    Docker::connect_with_unix(socket.to_str().unwrap(), 5, bollard::API_DEFAULT_VERSION).unwrap()
}

#[tokio::test]
async fn the_data_volume_is_asked_what_it_was_made_of() {
    let temp = tempfile::tempdir().unwrap();
    let docker = engine_with_data_volume(
        temp.path(),
        "200 OK",
        r#"{"Name":"ghostship-data","Driver":"local","Mountpoint":"/x","Labels":{},"Scope":"local","Options":{"type":"none","o":"bind","device":"/srv/ghost"}}"#,
    );
    let own = read(Some(&docker), &ID[..12], Path::new("/data")).await;
    assert!(path(&own, "/srv/ghost", true).is_some());
    assert!(!own.unknown);

    // Docker says `null` for a volume made with no options; a socket proxy
    // may refuse the question.
    for (status, body) in [
        (
            "200 OK",
            r#"{"Name":"ghostship-data","Driver":"local","Mountpoint":"/x","Labels":null,"Scope":"local","Options":null}"#,
        ),
        ("403 Forbidden", r#"{"message":"not allowed"}"#),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let docker = engine_with_data_volume(temp.path(), status, body);
        let own = read(Some(&docker), &ID[..12], Path::new("/data")).await;
        assert_eq!(path(&own, "/srv/media", true), None, "{status}");
    }

    let temp = tempfile::tempdir().unwrap();
    let docker = engine_with_data_volume(temp.path(), "500 Error", r#"{"message":"busy"}"#);
    let own = read(Some(&docker), &ID[..12], Path::new("/data")).await;
    let why = path(&own, "/srv/media", true).unwrap();
    assert!(why.contains("didn't answer"), "{why}");
}
