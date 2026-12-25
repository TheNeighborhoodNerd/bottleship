#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;

use std::path::Path;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn folder(role: FolderRole, path: &Path) -> StackFolder {
    StackFolder {
        role,
        index: 0,
        path: path.to_path_buf(),
    }
}

fn hash(bytes: &[u8]) -> String {
    format!("h{}", bytes.len())
}

fn stacks_in(folders: &[StackFolder]) -> Vec<StackSummary> {
    let (files, _) = find_files(folders, &hash);
    group(files, true, true)
}

#[test]
fn stacks_folder_subfolders_are_stacks() {
    let place = tempfile::tempdir().unwrap();
    let root = place.path().join("stacks");
    write(
        &root.join("media/a.container"),
        "[Container]\nImage=example.com/a:1\n",
    );
    write(
        &root.join("media/b.container"),
        "[Container]\nImage=example.com/b:1\n",
    );
    // Not a stack file, and a top-level file in a stacks folder: neither listed.
    write(&root.join("media/notes.txt"), "x");
    write(
        &root.join("loose.container"),
        "[Container]\nImage=example.com/c:1\n",
    );
    let stacks = stacks_in(&[folder(FolderRole::Stacks, &root)]);
    assert_eq!(stacks.len(), 1);
    let media = &stacks[0];
    assert_eq!(media.place.name, "media");
    assert_eq!(media.place.role, FolderRole::Stacks);
    assert_eq!(media.place.kind, StackKind::Quadlet);
    assert!(media.writable);
    let names: Vec<&str> = media.files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(names, ["a.container", "b.container"]);
    let units: Vec<&str> = media.units.iter().map(|unit| unit.name.as_str()).collect();
    assert_eq!(units, ["a.service", "b.service"]);
}

#[test]
fn top_level_pod_groups_its_containers() {
    let place = tempfile::tempdir().unwrap();
    let root = place.path().join("quadlets");
    write(&root.join("media.pod"), "[Pod]\n");
    write(
        &root.join("a.container"),
        "[Container]\nImage=example.com/a:1\nPod=media.pod\n",
    );
    write(
        &root.join("b.container"),
        "[Container]\nImage=example.com/b:1\n",
    );
    let stacks = stacks_in(&[folder(FolderRole::Quadlets, &root)]);
    assert_eq!(stacks.len(), 2);
    let pod = stacks
        .iter()
        .find(|stack| stack.place.name == "media")
        .unwrap();
    let names: Vec<&str> = pod.files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(names, ["a.container", "media.pod"]);
    let loose = stacks
        .iter()
        .find(|stack| stack.place.name == LOOSE_FILES)
        .unwrap();
    assert_eq!(loose.files.len(), 1);
    assert!(
        stacks.iter().all(|stack| !stack.writable),
        "the person's own folder"
    );
}

#[test]
fn compose_projects_are_stacks() {
    let place = tempfile::tempdir().unwrap();
    let root = place.path().join("compose");
    write(
        &root.join("blog/compose.yaml"),
        "services:\n  web:\n    image: example.com/blog:1\n",
    );
    write(&root.join("empty/readme.yaml"), "a: 1\n");
    let stacks = stacks_in(&[folder(FolderRole::Compose, &root)]);
    assert_eq!(stacks.len(), 1);
    assert_eq!(stacks[0].place.kind, StackKind::Compose);
    assert_eq!(stacks[0].place.name, "blog");
    assert!(!stacks[0].writable);
    assert!(stacks[0].units.is_empty());
}

#[test]
fn protected_stacks_are_marked() {
    let place = tempfile::tempdir().unwrap();
    let root = place.path().join("stacks");
    write(
        &root.join("self/ghostship.container"),
        "[Container]\nImage=ghcr.io/x/ghostship:1\n",
    );
    write(
        &root.join("kept/web.container"),
        "[Container]\nImage=example.com/web:1\nLabel=ghostship.protected=true\n",
    );
    let stacks = stacks_in(&[folder(FolderRole::Stacks, &root)]);
    assert_eq!(stacks.len(), 2);
    for stack in &stacks {
        assert!(stack.protected && !stack.writable, "{}", stack.place.name);
    }
}

#[test]
fn selinux_warnings_only_on_selinux() {
    let place = tempfile::tempdir().unwrap();
    let root = place.path().join("stacks");
    write(
        &root.join("media/web.container"),
        "[Container]\nImage=example.com/web:1\nVolume=/srv/media:/media\n",
    );
    let folders = [folder(FolderRole::Stacks, &root)];
    let (files, _) = find_files(&folders, &hash);
    let on = group(files.clone(), true, true);
    assert_eq!(on[0].warnings.len(), 1);
    assert_eq!(on[0].warnings[0].kind, WarningKind::SelinuxNoLabel);
    let off = group(files, true, false);
    assert!(off[0].warnings.is_empty());
}

#[test]
fn a_unit_made_twice_is_a_clash() {
    let place = tempfile::tempdir().unwrap();
    let root = place.path().join("stacks");
    write(
        &root.join("one/web.container"),
        "[Container]\nImage=example.com/a:1\n",
    );
    write(
        &root.join("two/web.container"),
        "[Container]\nImage=example.com/b:1\n",
    );
    let stacks = stacks_in(&[folder(FolderRole::Stacks, &root)]);
    for stack in &stacks {
        assert!(stack.warnings.iter().any(
            |warning| warning.kind == WarningKind::NameClash && warning.detail == "web.service"
        ));
    }
}

#[test]
fn links_are_never_read() {
    let place = tempfile::tempdir().unwrap();
    let root = place.path().join("stacks");
    let outside = place.path().join("outside");
    write(
        &outside.join("x.container"),
        "[Container]\nImage=example.com/x:1\n",
    );
    std::fs::create_dir_all(root.join("real")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("linked")).unwrap();
    std::os::unix::fs::symlink(outside.join("x.container"), root.join("real/x.container")).unwrap();
    let stacks = stacks_in(&[folder(FolderRole::Stacks, &root)]);
    assert!(stacks.is_empty(), "{stacks:?}");
    // The stacks folder itself as a link: not opened.
    let link = place.path().join("link-to-stacks");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    assert!(stacks_in(&[folder(FolderRole::Stacks, &link)]).is_empty());
}

#[test]
fn files_are_read_for_one_stack_only() {
    let place = tempfile::tempdir().unwrap();
    let root = place.path().join("stacks");
    write(
        &root.join("media/web.container"),
        "[Container]\nImage=example.com/web:1\n",
    );
    write(
        &root.join("other/db.container"),
        "[Container]\nImage=example.com/db:1\n",
    );
    let folders = [folder(FolderRole::Stacks, &root)];
    let media = StackPlace {
        kind: StackKind::Quadlet,
        role: FolderRole::Stacks,
        folder: 0,
        name: "media".into(),
    };
    let files = read_files(&folders, &media).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "web.container");
    assert!(files[0].text.contains("example.com/web:1"));
    // A folder this machine doesn't name, and a stack that isn't there.
    let elsewhere = StackPlace {
        folder: 3,
        ..media.clone()
    };
    assert!(read_files(&folders, &elsewhere).is_err());
    let gone = StackPlace {
        name: "gone".into(),
        ..media
    };
    assert!(read_files(&folders, &gone).is_err());
}
