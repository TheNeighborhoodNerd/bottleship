#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;

use ghostship_proto::stacks::FolderRole;

fn hash(bytes: &[u8]) -> String {
    format!(
        "h{}-{}",
        bytes.len(),
        bytes.iter().map(|b| u32::from(*b)).sum::<u32>()
    )
}

fn media() -> StackPlace {
    StackPlace {
        kind: StackKind::Quadlet,
        role: FolderRole::Stacks,
        folder: 0,
        name: "media".into(),
    }
}

fn file(name: &str, text: &str) -> (String, Vec<u8>) {
    (name.to_string(), text.as_bytes().to_vec())
}

struct Place {
    _temp: tempfile::TempDir,
    root: PathBuf,
    data: PathBuf,
}

fn place() -> Place {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("stacks");
    let data = temp.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    Place {
        _temp: temp,
        root,
        data,
    }
}

fn write(
    at: &Place,
    files: &[(String, Vec<u8>)],
    expect: &[StackFileMark],
) -> Result<Vec<(String, String)>, String> {
    write_stack(
        &at.root,
        &media(),
        &previous_dir(&at.data, &media()),
        files,
        &[],
        expect,
        &hash,
    )
    .map(|written| written.marks)
}

fn mark(name: &str, text: &str) -> StackFileMark {
    StackFileMark {
        name: name.into(),
        hmac: hash(text.as_bytes()),
    }
}

fn new_mark(name: &str) -> StackFileMark {
    StackFileMark {
        name: name.into(),
        hmac: String::new(),
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn writes_only_inside_the_stack_folder() {
    let at = place();
    let marks = write(
        &at,
        &[file("web.container", "v1")],
        &[new_mark("web.container")],
    )
    .unwrap();
    assert_eq!(marks, [("web.container".to_string(), hash(b"v1"))]);
    assert_eq!(read(&at.root.join("media/web.container")), "v1");
    let listed: Vec<_> = std::fs::read_dir(&at.root).unwrap().flatten().collect();
    assert_eq!(listed.len(), 1, "only the stack folder");
    let inside: Vec<_> = std::fs::read_dir(at.root.join("media"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(inside.len(), 1, "no part file left");
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(at.root.join("media/web.container"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, FILE_MODE);
}

#[test]
fn a_linked_stack_folder_is_refused() {
    let at = place();
    let elsewhere = at.data.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, at.root.join("media")).unwrap();
    assert!(write(&at, &[file("web.container", "v1")], &[]).is_err());
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[test]
fn a_linked_file_is_refused() {
    let at = place();
    std::fs::create_dir_all(at.root.join("media")).unwrap();
    let target = at.data.join("target.container");
    std::fs::write(&target, "theirs").unwrap();
    std::os::unix::fs::symlink(&target, at.root.join("media/web.container")).unwrap();
    assert!(
        write(
            &at,
            &[file("web.container", "mine")],
            &[mark("web.container", "theirs")]
        )
        .is_err()
    );
    assert_eq!(read(&target), "theirs");
}

#[test]
fn a_swapped_parent_is_caught() {
    let at = place();
    let root = open_root(&at.root).unwrap();
    let dir = open_stack(&root, "media", true).unwrap().unwrap();
    // The folder is moved away and a link put in its place after opening.
    let moved = at.data.join("moved");
    std::fs::rename(&at.root, &moved).unwrap();
    let lure = at.data.join("lure");
    std::fs::create_dir_all(lure.join("media")).unwrap();
    std::os::unix::fs::symlink(&lure, &at.root).unwrap();
    write_in(
        &dir,
        StackKind::Quadlet,
        &previous_dir(&at.data, &media()),
        &[file("web.container", "v1")],
        &[],
        &[],
        &hash,
    )
    .unwrap();
    assert_eq!(read(&moved.join("media/web.container")), "v1");
    assert_eq!(std::fs::read_dir(lure.join("media")).unwrap().count(), 0);
    // And a fresh write through the link is refused.
    assert!(write(&at, &[file("web.container", "v2")], &[]).is_err());
}

#[test]
fn a_changed_file_is_refused() {
    let at = place();
    write(&at, &[file("web.container", "v1")], &[]).unwrap();
    write(
        &at,
        &[file("web.container", "v2")],
        &[mark("web.container", "v1")],
    )
    .unwrap();
    let previous = previous_dir(&at.data, &media());
    // Someone edits it on the machine; the editor still has v2's hash.
    std::fs::write(at.root.join("media/web.container"), "by hand").unwrap();
    let why = write(
        &at,
        &[file("web.container", "v3")],
        &[mark("web.container", "v2")],
    )
    .unwrap_err();
    assert!(why.contains("changed on the machine"), "{why}");
    assert_eq!(read(&at.root.join("media/web.container")), "by hand");
    assert_eq!(read(&previous.join("web.container")), "v1");
    // Writing over a file the editor never saw is refused too.
    assert!(write(&at, &[file("web.container", "v3")], &[]).is_err());
}

#[test]
fn must_not_exist_yet() {
    let at = place();
    write(&at, &[file("web.container", "v1")], &[]).unwrap();
    assert!(
        write(
            &at,
            &[file("web.container", "v2")],
            &[new_mark("web.container")]
        )
        .is_err()
    );
}

#[test]
fn previous_is_kept_and_undo_swaps() {
    let at = place();
    let previous = previous_dir(&at.data, &media());
    write(&at, &[file("web.container", "v1")], &[]).unwrap();
    write(
        &at,
        &[file("web.container", "v2")],
        &[mark("web.container", "v1")],
    )
    .unwrap();
    assert_eq!(read(&previous.join("web.container")), "v1");
    // Undo checks the stack is as last seen.
    assert!(
        undo_stack(
            &at.root,
            &media(),
            &previous,
            Some(&[mark("web.container", "other")]),
            &hash
        )
        .is_err()
    );
    assert_eq!(read(&at.root.join("media/web.container")), "v2");
    let undone = undo_stack(
        &at.root,
        &media(),
        &previous,
        Some(&[mark("web.container", "v2")]),
        &hash,
    )
    .unwrap();
    assert!(undone.kept);
    assert_eq!(read(&at.root.join("media/web.container")), "v1");
    assert_eq!(read(&previous.join("web.container")), "v2");
    undo_stack(&at.root, &media(), &previous, None, &hash).unwrap();
    assert_eq!(read(&at.root.join("media/web.container")), "v2");
}

#[test]
fn a_failure_halfway_puts_back() {
    let at = place();
    write(&at, &[file("a.container", "old")], &[]).unwrap();
    // A folder where the second file should go: its rename fails.
    std::fs::create_dir_all(at.root.join("media/b.container")).unwrap();
    let why = write(
        &at,
        &[file("a.container", "new"), file("b.container", "new")],
        &[mark("a.container", "old")],
    )
    .unwrap_err();
    assert!(why.contains("put back"), "{why}");
    assert_eq!(read(&at.root.join("media/a.container")), "old");
}

#[test]
fn remove_then_undo_brings_it_back() {
    let at = place();
    let previous = previous_dir(&at.data, &media());
    write(&at, &[file("web.container", "v1")], &[]).unwrap();
    // Remove needs the stack as last seen.
    assert!(remove_stack_files(&at.root, &media(), &previous, &[], &hash).is_err());
    assert!(at.root.join("media/web.container").exists());
    remove_stack_files(
        &at.root,
        &media(),
        &previous,
        &[mark("web.container", "v1")],
        &hash,
    )
    .unwrap();
    assert!(!at.root.join("media").exists());
    undo_stack(&at.root, &media(), &previous, Some(&[]), &hash).unwrap();
    assert_eq!(read(&at.root.join("media/web.container")), "v1");
}

#[test]
fn undo_without_a_previous_version_says_so() {
    let at = place();
    let why = undo_stack(
        &at.root,
        &media(),
        &previous_dir(&at.data, &media()),
        None,
        &hash,
    )
    .unwrap_err();
    assert!(why.contains("No earlier version"), "{why}");
}

#[test]
fn bad_names_are_never_written() {
    let at = place();
    assert!(write(&at, &[file("../x.container", "v1")], &[]).is_err());
    let bad_stack = StackPlace {
        name: "../etc".into(),
        ..media()
    };
    assert!(
        write_stack(
            &at.root,
            &bad_stack,
            &previous_dir(&at.data, &bad_stack),
            &[file("web.container", "v1")],
            &[],
            &[],
            &hash,
        )
        .is_err()
    );
    assert_eq!(std::fs::read_dir(&at.root).unwrap().count(), 0);
}

#[test]
fn removing_a_file_needs_its_mark() {
    let at = place();
    write(
        &at,
        &[file("a.container", "a"), file("b.container", "b")],
        &[],
    )
    .unwrap();
    let previous = previous_dir(&at.data, &media());
    let without = write_stack(
        &at.root,
        &media(),
        &previous,
        &[],
        &["b.container".to_string()],
        &[mark("a.container", "a")],
        &hash,
    );
    assert!(without.is_err());
    assert!(at.root.join("media/b.container").exists());
    write_stack(
        &at.root,
        &media(),
        &previous,
        &[],
        &["b.container".to_string()],
        &[mark("b.container", "b")],
        &hash,
    )
    .unwrap();
    assert!(!at.root.join("media/b.container").exists());
}

#[test]
fn a_change_whose_previous_wasnt_kept_says_so() {
    let at = place();
    write(&at, &[file("web.container", "v1")], &[]).unwrap();
    // The previous folder can't be made: a file is in its way.
    let previous = at.data.join("blocked");
    std::fs::write(&previous, "x").unwrap();
    let written = write_stack(
        &at.root,
        &media(),
        &previous.join("media"),
        &[file("web.container", "v2")],
        &[],
        &[mark("web.container", "v1")],
        &hash,
    )
    .unwrap();
    assert!(!written.kept);
    assert_eq!(read(&at.root.join("media/web.container")), "v2");
}

#[test]
fn a_compose_stacks_dot_env_is_written_undone_and_removed() {
    let at = place();
    let stack = StackPlace {
        kind: StackKind::Compose,
        role: FolderRole::ComposeStacks,
        ..media()
    };
    let previous = previous_dir(&at.data, &stack);
    let write = |files: &[(String, Vec<u8>)], expect: &[StackFileMark]| {
        write_stack(&at.root, &stack, &previous, files, &[], expect, &hash).unwrap();
    };
    let env = at.root.join("media/.env");
    write(&[file("compose.yaml", "c"), file(".env", "v1")], &[]);
    write(&[file(".env", "v2")], &[mark(".env", "v1")]);
    assert_eq!(read(&env), "v2");
    assert_eq!(read(&previous.join(".env")), "v1");
    let now = [mark("compose.yaml", "c"), mark(".env", "v2")];
    undo_stack(&at.root, &stack, &previous, Some(&now), &hash).unwrap();
    assert_eq!(read(&env), "v1");
    let now = [mark("compose.yaml", "c"), mark(".env", "v1")];
    remove_stack_files(&at.root, &stack, &previous, &now, &hash).unwrap();
    assert!(!at.root.join("media").exists());
    undo_stack(&at.root, &stack, &previous, Some(&[]), &hash).unwrap();
    assert_eq!(read(&env), "v1");
}

fn compose_media() -> StackPlace {
    StackPlace {
        kind: StackKind::Compose,
        role: FolderRole::ComposeStacks,
        ..media()
    }
}

#[test]
fn undo_leaves_alone_a_dot_env_the_change_didnt_touch() {
    let at = place();
    let stack = compose_media();
    let previous = previous_dir(&at.data, &stack);
    let write = |files: &[(String, Vec<u8>)], expect: &[StackFileMark]| {
        write_stack(&at.root, &stack, &previous, files, &[], expect, &hash).unwrap();
    };
    let env = at.root.join("media/.env");
    write(&[file("compose.yaml", "c1")], &[]);
    std::fs::write(&env, "own").unwrap();
    // A change to another file, as a Git deploy makes.
    write(&[file("compose.yaml", "c2")], &[mark("compose.yaml", "c1")]);
    assert!(!previous.join(".env").exists());
    std::fs::write(&env, "later").unwrap();
    let now = [mark("compose.yaml", "c2"), mark(".env", "later")];
    undo_stack(&at.root, &stack, &previous, Some(&now), &hash).unwrap();
    assert_eq!(read(&env), "later");
    assert_eq!(read(&at.root.join("media/compose.yaml")), "c1");
}

#[test]
fn undo_empties_a_dot_env_the_change_made() {
    let at = place();
    let stack = compose_media();
    let previous = previous_dir(&at.data, &stack);
    let write = |files: &[(String, Vec<u8>)], expect: &[StackFileMark]| {
        write_stack(&at.root, &stack, &previous, files, &[], expect, &hash).unwrap();
    };
    let env = at.root.join("media/.env");
    write(&[file("compose.yaml", "c")], &[]);
    write(&[file(".env", "v1")], &[new_mark(".env")]);
    let now = [mark("compose.yaml", "c"), mark(".env", "v1")];
    undo_stack(&at.root, &stack, &previous, Some(&now), &hash).unwrap();
    assert_eq!(read(&env), "");
    let now = [mark("compose.yaml", "c"), mark(".env", "")];
    undo_stack(&at.root, &stack, &previous, Some(&now), &hash).unwrap();
    assert_eq!(read(&env), "v1");
}

#[test]
fn a_dot_env_that_cant_be_read_is_left_as_it_is() {
    let at = place();
    let stack = compose_media();
    let previous = previous_dir(&at.data, &stack);
    let write = |files: &[(String, Vec<u8>)], expect: &[StackFileMark]| {
        write_stack(&at.root, &stack, &previous, files, &[], expect, &hash)
    };
    write(&[file("compose.yaml", "c1")], &[]).unwrap();
    let env = at.root.join("media/.env");
    let big = "a".repeat(MAX_FILE_BYTES + 1);
    std::fs::write(&env, &big).unwrap();
    // The other files still change, the stack is still removed.
    write(&[file("compose.yaml", "c2")], &[mark("compose.yaml", "c1")]).unwrap();
    assert!(write(&[file(".env", "new")], &[new_mark(".env")]).is_err());
    remove_stack_files(
        &at.root,
        &stack,
        &previous,
        &[mark("compose.yaml", "c2")],
        &hash,
    )
    .unwrap();
    assert_eq!(read(&env), big);

    std::fs::remove_file(&env).unwrap();
    std::os::unix::fs::symlink("elsewhere", &env).unwrap();
    assert!(write(&[file(".env", "new")], &[new_mark(".env")]).is_err());
    write(&[file("compose.yaml", "c3")], &[]).unwrap();
    assert!(std::fs::symlink_metadata(&env).unwrap().is_symlink());
}
