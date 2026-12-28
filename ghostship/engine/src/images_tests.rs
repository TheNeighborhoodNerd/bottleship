#![allow(clippy::unwrap_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt;

use super::*;

#[test]
fn references_split_into_name_and_tag() {
    assert_eq!(
        split_reference("nginx"),
        ("nginx".to_string(), "latest".to_string())
    );
    assert_eq!(
        split_reference("nginx:1.27"),
        ("nginx".to_string(), "1.27".to_string())
    );
    assert_eq!(
        split_reference("registry.example:5000/team/app:keep"),
        (
            "registry.example:5000/team/app".to_string(),
            "keep".to_string()
        )
    );
    assert_eq!(
        split_reference("registry.example:5000/team/app"),
        (
            "registry.example:5000/team/app".to_string(),
            "latest".to_string()
        )
    );
}

#[test]
fn images_need_their_word() {
    assert!(refusal(&["containers".to_string()]).is_some());
    assert_eq!(refusal(&[WORD.to_string()]), None);
}

fn scratch() -> tempfile::TempDir {
    tempfile::tempdir().unwrap_or_else(|why| panic!("{why}"))
}

#[test]
fn a_dead_move_blocks_nobody_and_a_slow_one_keeps_its_place() {
    let dir = scratch();
    let data = dir.path();
    let start = Instant::now();
    let after = |seconds| start + Duration::from_secs(seconds);
    let idle = ghostship_proto::app_files::IDLE_SECONDS;
    // Each kind has places of its own.
    for name in ["file-1", "file-2"] {
        assert_eq!(reserve(data, name, Kind::AppFile, start), Ok(vec![]));
    }
    assert!(reserve(data, "file-3", Kind::AppFile, after(1)).is_err());
    for name in ["image-1", "image-2"] {
        assert_eq!(reserve(data, name, Kind::Image, start), Ok(vec![]));
    }
    assert!(reserve(data, "image-3", Kind::Image, after(1)).is_err());

    // One is being worked on, the other was left: only that one goes.
    let working = Working::on(data, "file-1");
    assert_eq!(
        reserve(data, "file-3", Kind::AppFile, after(idle + 5)),
        Ok(vec!["file-2".to_string()])
    );
    assert_eq!(
        time_left(data, "file-1", after(idle + 5)),
        Some(Kind::AppFile.patience())
    );
    drop(working);
    assert_eq!(
        time_left(data, "file-1", after(2 * idle)),
        Some(Duration::ZERO)
    );
    assert_eq!(time_left(data, "file-2", start), None);

    // An image that began long ago but was read just now stays.
    let long = MOVE_SECONDS + 60;
    if let Some(one) = moves().get_mut(&(data.to_path_buf(), "image-1".to_string())) {
        one.last = after(long - 10);
    }
    let gone = reserve(data, "image-3", Kind::Image, after(long)).unwrap();
    assert!(gone.contains(&"image-2".to_string()));
    assert!(!gone.contains(&"image-1".to_string()));
    assert!(reserve(data, "image-4", Kind::Image, after(long)).is_err());
}

#[tokio::test]
async fn a_save_stops_when_its_move_is_ended() {
    let dir = scratch();
    let data = dir.path().to_path_buf();
    let name = "aabbccddeeff00112233445566778800";
    let file = path(&data, name, "tar").unwrap();
    // An engine that sends a little and then goes on working.
    let sent = futures_util::stream::iter([Ok(hyper::body::Bytes::from_static(b"some"))])
        .chain(futures_util::stream::pending());
    let from = data.clone();
    let saving =
        tokio::spawn(async move { save(&from, name, Kind::Image, (4, 100), "it", sent).await });
    let soon = Duration::from_secs(20);
    tokio::time::timeout(soon, async {
        while !file.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    end_asked(&data, name).await;
    let ended = tokio::time::timeout(soon, saving).await.unwrap().unwrap();
    assert!(ended.is_err());
    assert!(!file.exists());
    assert_eq!(number(&data, name), None);

    // Ended before it had its place: it doesn't begin.
    let early = "aabbccddeeff00112233445566778801";
    end_asked(&data, early).await;
    let never = futures_util::stream::pending();
    let ended = save(&data, early, Kind::Image, (4, 100), "it", never);
    assert!(tokio::time::timeout(soon, ended).await.unwrap().is_err());
    assert!(!path(&data, early, "tar").unwrap().exists());
    assert_eq!(number(&data, early), None);
}

#[tokio::test]
async fn a_copy_left_behind_goes_by_itself() {
    let dir = scratch();
    let name = "aabbccddeeff00112233445566778899";
    import_start(dir.path(), name, 5).await.unwrap();
    let file = path(dir.path(), name, "tar").unwrap();
    let key = (dir.path().to_path_buf(), name.to_string());
    assert!(file.exists());
    // As if nothing had happened to it for long.
    let Some(long_ago) = Instant::now().checked_sub(Duration::from_secs(MOVE_SECONDS)) else {
        // A machine that only just started has no such moment.
        return end(dir.path(), name).await;
    };
    moves().get_mut(&key).unwrap().last = long_ago;
    drop_when_given_up(dir.path().to_path_buf(), name.to_string()).await;
    assert!(!file.exists());
    assert!(!moves().contains_key(&key));
}

#[tokio::test]
async fn nothing_half_moved_is_left_after_a_start() {
    let dir = scratch();
    // Nothing there yet is fine.
    clear_moves(dir.path()).unwrap();
    let name = "00112233445566778899aabbccddeeff";
    import_start(dir.path(), name, 5).await.unwrap();
    std::fs::write(dir.path().join("keys"), "kept").unwrap();
    clear_moves(dir.path()).unwrap();
    assert!(!folder(dir.path()).exists());
    assert!(dir.path().join("keys").exists());
    release(dir.path(), name);
    // And the next one makes its folder again.
    import_start(dir.path(), name, 5).await.unwrap();
    end(dir.path(), name).await;
}

#[tokio::test]
async fn uploads_arrive_in_order_and_whole() {
    let dir = scratch();
    let data = dir.path().to_path_buf();
    let name = "0123456789abcdef0123456789abcdef";
    import_start(&data, name, 6)
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    import_page(&data, name, 0, b"abc")
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    // Out of order, or past the size said, is refused.
    assert!(import_page(&data, name, 0, b"abc").await.is_err());
    assert!(import_page(&data, name, 3, b"defg").await.is_err());
    import_page(&data, name, 3, b"def")
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(expected(&data, name).await, Ok(6));
    end(&data, name).await;
    assert!(expected(&data, name).await.is_err());
    // Names are checked: no path tricks.
    assert!(import_start(&data, "../../etc/passwd", 6).await.is_err());
}

#[tokio::test]
async fn export_streams_in_pages() {
    let dir = scratch();
    let data = dir.path().to_path_buf();
    let name = "fedcba9876543210fedcba9876543210";
    std::fs::create_dir_all(folder(&data)).unwrap_or_else(|why| panic!("{why}"));
    let whole = vec![7_u8; PAGE_BYTES + 10];
    std::fs::write(path(&data, name, "tar").unwrap_or_default(), &whole)
        .unwrap_or_else(|why| panic!("{why}"));
    let (first, last) = export_page(&data, name, 0)
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!((first.len(), last), (PAGE_BYTES, false));
    let (second, last) = export_page(&data, name, PAGE_BYTES as u64)
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!((second.len(), last), (10, true));
    end(&data, name).await;
    assert!(export_page(&data, name, 0).await.is_err());
}

#[tokio::test]
async fn at_most_two_move_at_once() {
    let dir = scratch();
    let data = dir.path().to_path_buf();
    import_start(&data, "00000000000000000000000000000001", 1)
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    import_start(&data, "00000000000000000000000000000002", 1)
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    assert!(
        import_start(&data, "00000000000000000000000000000003", 1)
            .await
            .is_err()
    );
    // Ending one gives its place back, and its files are owner-only.
    let tar = path(&data, "00000000000000000000000000000002", "tar").unwrap();
    let mode = std::fs::metadata(tar).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    end(&data, "00000000000000000000000000000001").await;
    import_start(&data, "00000000000000000000000000000003", 1)
        .await
        .unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn moves_keep_room_on_the_disk() {
    assert!(room_for(KEEP_FREE_BYTES + 10, 10));
    assert!(!room_for(KEEP_FREE_BYTES + 9, 10));
    assert!(!room_for(0, 0));
    assert!(room_for(u64::MAX, u64::MAX - KEEP_FREE_BYTES));
}

fn held(name: &str, made_from: &str, image: Option<&str>) -> Held {
    Held {
        name: name.to_string(),
        container: "web".to_string(),
        made_from: made_from.to_string(),
        image: image.map(str::to_string),
    }
}

#[test]
fn a_name_a_container_uses_is_found_however_it_is_written() {
    let names = [held("docker.io/library/nginx:latest", "a", Some("a"))];
    for same in [
        "nginx",
        "nginx:latest",
        "library/nginx",
        "docker.io/library/nginx:latest",
        "index.docker.io/library/nginx",
        "localhost/nginx",
        " nginx ",
    ] {
        assert_eq!(holder(&names, same), Some("web"), "{same}");
    }
    for other in [
        "nginx:1.27",
        "nginx2",
        "team/nginx",
        "registry.example/nginx",
    ] {
        assert_eq!(holder(&names, other), None, "{other}");
    }
    let local = [held("localhost/app:keep", "a", Some("a"))];
    assert_eq!(holder(&local, "app:keep"), Some("web"));
    assert_eq!(holder(&local, "app"), None);
}

#[test]
fn a_held_name_has_moved_only_onto_another_image() {
    // The same image, and the image its container runs, are no move.
    let one = held("app:latest", "a", Some("a"));
    assert!(!moved(&one, Some("a")));
    assert!(moved(&one, Some("b")));
    assert!(!moved(&one, None));
    // After an update the name says a newer image than an old container runs.
    let newer = held("app:latest", "a", Some("b"));
    assert!(!moved(&newer, Some("b")));
    assert!(!moved(&newer, Some("a")));
    assert!(moved(&newer, Some("c")));
    // A name no image had: only its container's own image may take it.
    let gone = held("app:latest", "a", None);
    assert!(!moved(&gone, Some("a")));
    assert!(moved(&gone, Some("b")));
}

#[test]
fn saving_a_container_as_an_image_needs_console() {
    use ghostship_proto::images::ImageAct;
    let commit = ImageAct::Commit {
        container: "web".into(),
        image: "web:kept".into(),
        comment: String::new(),
    };
    let images = vec![WORD.to_string()];
    let both = vec![WORD.to_string(), "console".to_string()];
    assert!(act_refusal(&commit, &images).is_some());
    assert_eq!(act_refusal(&commit, &both), None);
    let tag = ImageAct::Tag {
        source: "a".into(),
        target: "b".into(),
    };
    assert_eq!(act_refusal(&tag, &images), None);
}

fn stack_file(name: &str, text: &str) -> crate::stacks::FoundFile {
    crate::stacks::FoundFile {
        role: ghostship_proto::stacks::FolderRole::Quadlets,
        folder: 0,
        dir: None,
        name: name.to_string(),
        text: text.to_string(),
        hmac: String::new(),
    }
}

#[test]
fn a_name_a_stack_file_uses_is_held_with_no_container() {
    let files = [
        stack_file("web.container", "[Container]\nImage=app\n"),
        stack_file("web.env", "IMAGE=other:1\n"),
        stack_file(
            "compose.yaml",
            "services:\n  db:\n    image: example.com/db:16\n  web:\n    image: app\n",
        ),
        stack_file("notes.txt", "Image=never:1\n"),
    ];
    let named = names_in_files(&files);
    let names: Vec<&str> = named.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["app", "example.com/db:16"]);
    assert_eq!(named[0].by, "the stack file web.container");
    // As held names they stop a move however the name is written.
    let held: Vec<Held> = named
        .iter()
        .map(|one| Held {
            name: crate::update::reference(&one.name).unwrap(),
            container: one.by.clone(),
            made_from: String::new(),
            image: None,
        })
        .collect();
    assert_eq!(
        holder(&held, "docker.io/library/app:latest"),
        Some("the stack file web.container")
    );
    assert_eq!(holder(&held, "app:2"), None);
    // No image had the name: any image that takes it has moved it.
    assert!(moved(&held[0], Some("uploaded")));
}

fn listed(name: &str, image: &str, unit: Option<&str>) -> bollard::models::ContainerSummary {
    bollard::models::ContainerSummary {
        names: Some(vec![format!("/{name}")]),
        image: Some(image.to_string()),
        labels: unit
            .map(|unit| HashMap::from([("PODMAN_SYSTEMD_UNIT".to_string(), unit.to_string())])),
        ..Default::default()
    }
}

#[test]
fn a_quadlets_container_is_remembered_with_its_name() {
    let now = quadlets_in(&[
        listed("web", "example.com/web", Some("web.service")),
        listed("plain", "example.com/plain:1", None),
        listed(
            "composed",
            "example.com/c:1",
            Some("podman-compose@media.service"),
        ),
        listed("pinned", "sha256:abc", Some("pinned.service")),
    ]);
    assert_eq!(now.len(), 1);
    assert_eq!(
        now.get("web"),
        Some(&SeenQuadlet {
            unit: "web.service".to_string(),
            image: "example.com/web:latest".to_string(),
        })
    );
    // New: saved. The same again: nothing to save. A stopped one stays.
    let (first, full) = with_seen(&Seen::new(), &now);
    let first = first.unwrap();
    assert!(!full);
    assert_eq!(with_seen(&first, &now), (None, false));
    assert_eq!(with_seen(&first, &Seen::new()), (None, false));
    // Its image changed in the file: the new name takes the old one's place.
    let changed = quadlets_in(&[listed("web", "example.com/web:2", Some("web.service"))]);
    let (second, _) = with_seen(&first, &changed);
    assert_eq!(
        second.unwrap().get("web").unwrap().image,
        "example.com/web:2"
    );
}

#[test]
fn a_full_list_of_quadlets_takes_no_new_one_and_drops_none() {
    let mut all = Seen::new();
    for number in 0..MAX_SEEN {
        all.insert(
            format!("app{number}"),
            SeenQuadlet {
                unit: format!("app{number}.service"),
                image: "example.com/app:1".to_string(),
            },
        );
    }
    let new = quadlets_in(&[listed("late", "example.com/late:1", Some("late.service"))]);
    assert_eq!(with_seen(&all, &new), (None, true));
    // One already in it still follows its file.
    let known = quadlets_in(&[listed("app0", "example.com/app:2", Some("app0.service"))]);
    let (next, full) = with_seen(&all, &known);
    assert!(!full);
    assert_eq!(next.unwrap().len(), MAX_SEEN);
}

#[test]
fn remembered_quadlets_are_kept_in_the_data_folder() {
    let dir = tempfile::tempdir().unwrap();
    let now = quadlets_in(&[listed("web", "example.com/web:1", Some("web.service"))]);
    assert!(!remember_seen(dir.path(), &now));
    // Its container is gone (the unit stopped): still held.
    assert!(!remember_seen(dir.path(), &Seen::new()));
    let named = names_seen(dir.path()).unwrap();
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].name, "example.com/web:1");
    assert_eq!(named[0].by, "web (web.service)");
}

#[test]
fn a_broken_list_of_quadlets_is_an_error_and_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    // No file yet: nothing remembered.
    assert_eq!(names_seen(dir.path()).unwrap(), Vec::new());
    let path = dir.path().join("quadlet-images.json");
    std::fs::write(&path, "{ not what Ghostship wrote").unwrap();
    // Never "nothing remembered": no name may be moved while it reads so.
    let why = names_seen(dir.path()).unwrap_err();
    assert!(why.contains("quadlet-images.json"), "{why}");
    // And it isn't written over by what is seen now.
    let now = quadlets_in(&[listed("web", "example.com/web:1", Some("web.service"))]);
    assert!(!remember_seen(dir.path(), &now));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "{ not what Ghostship wrote"
    );
    // A folder where the file should be can't be read either.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(names_seen(dir.path()).is_err());
}
