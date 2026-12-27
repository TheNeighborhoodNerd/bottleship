#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::io::Write;

use super::*;

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection
}

fn machine(db: &Connection) -> String {
    crate::machines::add(db, "box", 0).unwrap().unwrap().0
}

fn account(db: &Connection, id: i64, role: &str) {
    db.execute(
        "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at)
         VALUES (?1, ?2, ?2, 'x', ?3, 0)",
        params![id, format!("person{id}"), role],
    )
    .unwrap();
}

fn place() -> StackPlace {
    StackPlace {
        kind: StackKind::Quadlet,
        role: FolderRole::Stacks,
        folder: 0,
        name: "web".into(),
    }
}

fn repository() -> Repository {
    Repository::parse(HostKind::Forgejo, "https://git.example.com/sam/stacks").unwrap()
}

/// A branch archive as Git hosts make it: everything under one top folder.
fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ::zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = ::zip::write::SimpleFileOptions::default()
        .compression_method(::zip::CompressionMethod::Deflated);
    for (path, bytes) in files {
        writer
            .start_file(format!("stacks-main/{path}"), options)
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn file(name: &str, text: &str) -> StackFile {
    StackFile {
        name: name.into(),
        text: text.into(),
    }
}

const WEB: &str = "[Container]\nImage=docker.io/library/nginx:1.27\n";

fn saved(db: &Connection, every: Option<i64>) -> StackGit {
    let machine = machine(db);
    account(db, 1, "admin");
    let place = place();
    let repository = repository();
    let id = save(
        db,
        &Setup {
            machine: &machine,
            place: &place,
            repository: &repository,
            branch: "main",
            path: "web",
            every_minutes: every,
            set_by: 1,
        },
        b"sealed",
        None,
    )
    .unwrap();
    by_id(db, id).unwrap().unwrap()
}

#[test]
fn only_the_folder_files_are_taken() {
    let bytes = archive(&[
        ("README.md", b"hello"),
        ("web/web.container", WEB.as_bytes()),
        ("web/notes.txt", b"not a stack file"),
        ("web/deeper/other.container", WEB.as_bytes()),
        ("db/db.container", WEB.as_bytes()),
    ]);
    let files = files_from_zip(&bytes, "web", StackKind::Quadlet).unwrap();
    assert_eq!(files, vec![file("web.container", WEB)]);
    // The top of the repository, when no folder is given.
    let top = archive(&[("web.container", WEB.as_bytes()), ("README.md", b"x")]);
    assert_eq!(
        files_from_zip(&top, "", StackKind::Quadlet).unwrap(),
        vec![file("web.container", WEB)]
    );
    assert_eq!(
        files_from_zip(&bytes, "nowhere", StackKind::Quadlet),
        Err(Refused::NoFiles)
    );
    assert_eq!(
        files_from_zip(b"not a zip", "", StackKind::Quadlet),
        Err(Refused::Zip)
    );
}

#[test]
fn a_repositorys_dot_env_is_left_out() {
    let bytes = archive(&[
        ("web/compose.yaml", b"services: {}\n"),
        ("web/.env", &[0xff, 0x00]),
        ("web/.gitignore", b"x"),
    ]);
    assert_eq!(
        files_from_zip(&bytes, "web", StackKind::Compose).unwrap(),
        vec![file("compose.yaml", "services: {}\n")]
    );
    let only = archive(&[("web/.env", b"PORT=80\n")]);
    assert_eq!(
        files_from_zip(&only, "web", StackKind::Compose),
        Err(Refused::NoFiles)
    );
}

#[test]
fn a_big_archive_is_refused() {
    assert_eq!(MAX_STACK_ARCHIVE, 16 * 1024 * 1024);
    let big = "#".repeat(MAX_FILE_BYTES + 1);
    let bytes = archive(&[("web/web.container", big.as_bytes())]);
    assert_eq!(
        files_from_zip(&bytes, "web", StackKind::Quadlet),
        Err(Refused::TooBig("web.container".into()))
    );
    let names: Vec<String> = (0..=MAX_STACK_FILES)
        .map(|n| format!("web/app{n}.container"))
        .collect();
    let many: Vec<(&str, &[u8])> = names
        .iter()
        .map(|name| (name.as_str(), WEB.as_bytes()))
        .collect();
    assert_eq!(
        files_from_zip(&archive(&many), "web", StackKind::Quadlet),
        Err(Refused::TooMany)
    );
    let binary = archive(&[("web/web.container", &[0xff, 0xfe, 0x00])]);
    assert_eq!(
        files_from_zip(&binary, "web", StackKind::Quadlet),
        Err(Refused::NotText("web.container".into()))
    );
}

#[test]
fn the_hash_covers_names_and_text_in_any_order() {
    let one = [file("a.container", WEB), file("b.volume", "[Volume]\n")];
    let two = [file("b.volume", "[Volume]\n"), file("a.container", WEB)];
    assert_eq!(version_hash(&one), version_hash(&two));
    let renamed = [file("c.container", WEB), file("b.volume", "[Volume]\n")];
    assert_ne!(version_hash(&one), version_hash(&renamed));
    // The separator keeps a name's end apart from a text's start.
    assert_ne!(
        version_hash(&[file("ab", "c")]),
        version_hash(&[file("a", "bc")])
    );
}

#[test]
fn first_version_waits_for_approval() {
    let db = db();
    let source = saved(&db, None);
    assert_eq!(source.approved_hash, None);
    let files = vec![file("web.container", WEB)];
    let hash = version_hash(&files);
    assert_eq!(
        decide(&source, &hash, &Ok(files.clone()), None, true),
        Decision::Hold(Held::First)
    );
    // Once approved, a later version without more power deploys.
    approve(&db, source.id, &hash, &power_lines(&files)).unwrap();
    let source = by_id(&db, source.id).unwrap().unwrap();
    let later = vec![file(
        "web.container",
        "[Container]\nImage=docker.io/library/nginx:1.28\n",
    )];
    assert_eq!(
        decide(
            &source,
            &version_hash(&later),
            &Ok(later.clone()),
            None,
            true
        ),
        Decision::Deploy
    );
    // One that asks for more waits.
    let stronger = vec![file(
        "web.container",
        "[Container]\nImage=docker.io/library/nginx:1.28\nNetwork=host\n",
    )];
    assert_eq!(
        decide(
            &source,
            &version_hash(&stronger),
            &Ok(stronger.clone()),
            None,
            true
        ),
        Decision::Hold(Held::Powers)
    );
    // So does one the checks refuse, or that can't be converted.
    assert_eq!(
        decide(&source, b"other", &Ok(later.clone()), Some("no"), true),
        Decision::Hold(Held::Refused("no".into()))
    );
    assert_eq!(
        decide(&source, b"other", &Err("bad".into()), None, true),
        Decision::Hold(Held::Convert("bad".into()))
    );
}

#[test]
fn the_same_version_is_not_deployed_again() {
    let db = db();
    let source = saved(&db, Some(5));
    let files = vec![file("web.container", WEB)];
    let hash = version_hash(&files);
    approve(&db, source.id, &hash, &power_lines(&files)).unwrap();
    let source = by_id(&db, source.id).unwrap().unwrap();
    assert_eq!(
        decide(&source, &hash, &Ok(files.clone()), None, true),
        Decision::Unchanged
    );
    // Nor is one already waiting held (and told) again.
    hold(&db, source.id, b"waiting", "reason").unwrap();
    let source = by_id(&db, source.id).unwrap().unwrap();
    assert_eq!(
        decide(&source, b"waiting", &Ok(files), None, true),
        Decision::Unchanged
    );
}

#[test]
fn a_former_admin_stops_automatic_deploys() {
    let db = db();
    let source = saved(&db, Some(5));
    let files = vec![file("web.container", WEB)];
    approve(&db, source.id, &version_hash(&files), &power_lines(&files)).unwrap();
    let source = by_id(&db, source.id).unwrap().unwrap();
    assert!(crate::gitpublish::still_admin(&db, source.set_by).unwrap());
    db.execute("UPDATE accounts SET role = 'member' WHERE id = 1", [])
        .unwrap();
    let still = crate::gitpublish::still_admin(&db, source.set_by).unwrap();
    assert!(!still);
    let later = vec![file("web.container", "[Container]\nImage=x:2\n")];
    assert_eq!(
        decide(&source, &version_hash(&later), &Ok(later), None, still),
        Decision::Stopped
    );
}

#[test]
fn polling_checks_on_its_interval_only() {
    let db = db();
    let source = saved(&db, Some(15));
    // Never checked: due now.
    assert_eq!(due(&db, 1_000).unwrap(), vec![source.id]);
    note_check(&db, source.id, 1_000, "unchanged").unwrap();
    assert!(due(&db, 1_000 + 14 * 60).unwrap().is_empty());
    assert_eq!(due(&db, 1_000 + 15 * 60).unwrap(), vec![source.id]);
    // A webhook-only source is never polled.
    db.execute("UPDATE stack_git SET every_minutes = NULL", [])
        .unwrap();
    assert!(due(&db, 1_000_000).unwrap().is_empty());
}

#[test]
fn a_changed_repository_starts_over() {
    let db = db();
    let source = saved(&db, None);
    approve(&db, source.id, b"hash", &["Privileged".into()]).unwrap();
    let place = place();
    let repository = repository();
    let mut setup = Setup {
        machine: &source.machine,
        place: &place,
        repository: &repository,
        branch: "main",
        path: "web",
        every_minutes: Some(60),
        set_by: 1,
    };
    // Only how often changed: the approval stays.
    save(&db, &setup, b"sealed", None).unwrap();
    let kept = by_id(&db, source.id).unwrap().unwrap();
    assert_eq!(kept.approved_hash.as_deref(), Some(&b"hash"[..]));
    assert_eq!(kept.approved_powers, vec!["Privileged".to_string()]);
    // Another branch: approved again from scratch.
    setup.branch = "next";
    save(&db, &setup, b"sealed", None).unwrap();
    let fresh = by_id(&db, source.id).unwrap().unwrap();
    assert_eq!(fresh.approved_hash, None);
    assert!(fresh.approved_powers.is_empty());
}

#[test]
fn compose_in_git_is_converted_for_a_quadlet_stack() {
    let compose = "services:\n  web:\n    image: docker.io/library/nginx:1.27\n";
    let files = vec![file("compose.yaml", compose)];
    let ready = ready_files(&files, &place(), true).unwrap();
    assert!(ready.iter().any(|file| file.name.ends_with(".container")));
    assert!(ready.iter().all(|file| file.name != "compose.yaml"));
    // A quadlet folder in Git is taken as it is.
    let quadlets = vec![file("web.container", WEB)];
    assert_eq!(ready_files(&quadlets, &place(), true).unwrap(), quadlets);
}

#[test]
fn git_adds_and_changes_but_never_removes() {
    let before = vec![file(".env", "PASSWORD=kept"), file("web.container", WEB)];
    let version = vec![file("web.container", "[Container]\nImage=x:2\n")];
    let merged = merge(&before, &version);
    assert_eq!(
        merged,
        vec![
            file(".env", "PASSWORD=kept"),
            file("web.container", "[Container]\nImage=x:2\n")
        ]
    );
    assert_eq!(changed(&before, &merged), version);
    assert!(changed(&merged, &merged).is_empty());
}

/// A source whose approved version is `files`.
fn approved_with(db: &Connection, files: &[StackFile]) -> StackGit {
    let source = saved(db, Some(5));
    approve(db, source.id, &version_hash(files), &power_lines(files)).unwrap();
    by_id(db, source.id).unwrap().unwrap()
}

fn decided(source: &StackGit, text: &str) -> Decision {
    let files = vec![file("web.container", text)];
    decide(
        source,
        &version_hash(&files),
        &Ok(files.clone()),
        None,
        true,
    )
}

#[test]
fn more_power_is_held() {
    let db = db();
    let source = approved_with(&db, &[file("web.container", WEB)]);
    for stronger in [
        "[Container]\nImage=docker.io/library/nginx:1.27\nVolume=/:/host\n",
        "[Container]\nImage=docker.io/library/nginx:1.27\nPodmanArgs=--privileged\n",
        "[Container]\nImage=docker.io/library/nginx:1.27\nVolume=/run/podman/podman.sock:/s\n",
    ] {
        assert_eq!(
            decided(&source, stronger),
            Decision::Hold(Held::Powers),
            "{stronger}"
        );
    }
}

#[test]
fn more_power_in_a_spelling_the_review_does_not_name_is_held() {
    let db = db();
    let source = approved_with(&db, &[file("web.container", WEB)]);
    for stronger in [
        "PodmanArgs=--privileged=True",
        "PodmanArgs=--cap-add=ALL",
        "PodmanArgs=--pid host",
        "PodmanArgs=--device=/dev/sda",
        "PodmanArgs=--security-opt label=disable",
        "SecurityLabelDisable=true",
        "UserNS=host",
        "Rootfs=/",
    ] {
        let text = format!("{WEB}{stronger}\n");
        assert_eq!(
            decided(&source, &text),
            Decision::Hold(Held::Powers),
            "{stronger}"
        );
    }
    // A new file of another kind, with a folder of the host in it.
    let pod = "apiVersion: v1\nkind: Pod\nmetadata:\n  name: p\nspec:\n  containers:\n    - name: c\n      image: docker.io/library/nginx:1.27\n      volumeMounts:\n        - name: host\n          mountPath: /host\n  volumes:\n    - name: host\n      hostPath:\n        path: /\n";
    let files = vec![
        file("web.container", WEB),
        file("p.kube", "[Kube]\nYaml=p.yaml\n"),
        file("p.yaml", pod),
    ];
    assert_eq!(
        decide(
            &source,
            &version_hash(&files),
            &Ok(files.clone()),
            None,
            true
        ),
        Decision::Hold(Held::Powers)
    );
}

#[test]
fn a_stack_with_powers_changes_only_its_free_keys_on_its_own() {
    let db = db();
    let strong = "[Container]\nImage=docker.io/library/nginx:1.27\nEnvironment=A=1\nPodmanArgs=--privileged\n";
    let source = approved_with(&db, &[file("web.container", strong)]);
    // The image, a value, a port: deployed on its own.
    let newer = "[Container]\nImage=docker.io/library/nginx:1.28\nEnvironment=A=2\nPublishPort=8080:80\nPodmanArgs=--privileged\n";
    assert_eq!(decided(&source, newer), Decision::Deploy);
    // Anything else waits, known to the review or not.
    for other in [
        strong.replace("--privileged", "--privileged --cap-add=ALL"),
        strong.replace("--privileged", "--privileged -v /:/host"),
        format!("{strong}SecurityLabelDisable=true\n"),
        format!("{strong}Label=ghostship.allow=console\n"),
    ] {
        assert_eq!(
            decided(&source, &other),
            Decision::Hold(Held::Powers),
            "{other}"
        );
    }
}

#[test]
fn a_compose_stack_with_powers_holds_a_spelling_the_review_does_not_name() {
    let strong =
        "services:\n  web:\n    image: docker.io/library/nginx:1.27\n    privileged: true\n";
    let approved = power_lines(&[file("compose.yaml", strong)]);
    let more = |text: &str| {
        power_lines(&[file("compose.yaml", text)])
            .into_iter()
            .any(|line| !approved.contains(&line))
    };
    // The image and a value change freely.
    assert!(!more(&strong.replace("1.27", "1.28")));
    assert!(!more(&format!("{strong}    environment:\n      A: b\n")));
    // More power, however it is written, is a new line.
    for added in [
        "    userns_mode: host\n",
        "    security_opt:\n      - label=disable\n",
        "    volumes_from:\n      - other\n",
        "    devices:\n      - source: /dev/sda\n        target: /dev/sda\n",
    ] {
        assert!(more(&format!("{strong}{added}")), "{added}");
    }
    // And from no power: a truth written as a word.
    let plain = "services:\n  web:\n    image: docker.io/library/nginx:1.27\n";
    let plain_lines = power_lines(&[file("compose.yaml", plain)]);
    let worded = power_lines(&[file(
        "compose.yaml",
        &format!("{plain}    privileged: \"true\"\n"),
    )]);
    assert!(worded.iter().any(|line| !plain_lines.contains(line)));
}

#[test]
fn same_power_deploys() {
    let db = db();
    let mounted = "[Container]\nImage=docker.io/library/nginx:1.27\nVolume=/etc/nginx:/c:ro\n";
    let source = approved_with(&db, &[file("web.container", mounted)]);
    // Only the image tag changes: same powers, deployed on its own.
    let newer = mounted.replace("1.27", "1.28");
    assert_eq!(decided(&source, &newer), Decision::Deploy);
    // Another folder of the machine is more (with stack_powers a stack may
    // mount any folder, so a new one is new reach).
    let other = mounted.replace("/etc/nginx", "/etc/ssh");
    assert_eq!(decided(&source, &other), Decision::Hold(Held::Powers));
    // So is writing where it only read.
    let writable = mounted.replace(":/c:ro", ":/c");
    assert_eq!(decided(&source, &writable), Decision::Hold(Held::Powers));
}

#[test]
fn reading_where_it_wrote_is_not_more() {
    let db = db();
    let writable = "[Container]\nImage=docker.io/library/nginx:1.27\nVolume=/srv/www:/w\n";
    let source = approved_with(&db, &[file("web.container", writable)]);
    let read_only = writable.replace(":/w", ":/w:ro");
    assert_eq!(decided(&source, &read_only), Decision::Deploy);
}

#[test]
fn approving_a_held_version_makes_it_approved() {
    let db = db();
    let source = approved_with(&db, &[file("web.container", WEB)]);
    let stronger = vec![file(
        "web.container",
        "[Container]\nImage=docker.io/library/nginx:1.27\nNetwork=host\n",
    )];
    let hash = version_hash(&stronger);
    hold(&db, source.id, &hash, GIT_HELD_REASON).unwrap();
    let held = by_id(&db, source.id).unwrap().unwrap();
    assert_eq!(held.held_reason.as_deref(), Some(GIT_HELD_REASON));
    approve(&db, source.id, &hash, &power_lines(&stronger)).unwrap();
    let source = by_id(&db, source.id).unwrap().unwrap();
    assert_eq!(source.held_hash, None);
    assert_eq!(source.held_reason, None);
    // Then a later change with the same powers deploys on its own.
    assert_eq!(
        decided(
            &source,
            "[Container]\nImage=docker.io/library/nginx:1.28\nNetwork=host\n"
        ),
        Decision::Deploy
    );
}

const GIT_HELD_REASON: &str = "it asks for more power than the approved one";

#[test]
fn a_dot_env_failure_is_logged_once() {
    use ghostship_proto::stacks::check::Refusal;
    // An older Ghostship's refusal, the way it reaches the check.
    let mut done = ghostship_proto::stacks::StackDone {
        id: 1,
        ok: false,
        message: Refusal::BadName(".env".into()).words(),
        watched: Vec::new(),
        summary: None,
        output: Vec::new(),
    };
    crate::machines::asks::older_dot_env(StackKind::Compose, &mut done);
    let setting = Refusal::ComposeSetting("COMPOSE_FILE".into()).words();
    for said in [done.message.as_str(), &setting] {
        let result = crate::stacks::words::git_result_failed(said);
        assert!(!told_already(None, &result, said));
        assert!(!told_already(Some("deployed"), &result, said));
        assert!(told_already(Some(&result), &result, said), "{said}");
    }
    // Any other failure is logged each time, as before.
    let other = "web couldn't start";
    assert!(!told_already(Some(other), other, other));
}
