#![allow(clippy::unwrap_used)]
use super::*;

fn settings_with(stacks: Vec<std::path::PathBuf>) -> Settings {
    Settings {
        stack_bind_roots: Vec::new(),
        stacks_host: Vec::new(),
        bottleship: String::new(),
        allowed: Vec::new(),
        data: std::path::PathBuf::new(),
        proc_dir: std::path::PathBuf::new(),
        sys_dir: std::path::PathBuf::new(),
        disks_dir: std::path::PathBuf::new(),
        journal: std::path::PathBuf::new(),
        system_bus: String::new(),
        socket: String::new(),
        systemd: None,
        subnets: Vec::new(),
        sweep_every: crate::neighbours::SWEEP_SECONDS,
        suricata_eve: None,
        quadlets: Vec::new(),
        compose: Vec::new(),
        ssh_file: None,
        drives_file: None,
        updates_file: None,
        autoupdate_file: None,
        registry_auth: Vec::new(),
        registry_hosts: Vec::new(),
        heartbeat: None,
        units: Vec::new(),
        snmp: Vec::new(),
        checks: Vec::new(),
        stacks,
        compose_stacks: None,
    }
}

#[test]
fn files_text_needs_stack_read() {
    let place = tempfile::tempdir().unwrap();
    let root = place.path().join("stacks");
    std::fs::create_dir_all(root.join("media")).unwrap();
    std::fs::write(
        root.join("media/web.container"),
        "[Container]\nImage=example.com/web:1\n",
    )
    .unwrap();
    let settings = settings_with(vec![root]);
    let media = StackPlace {
        kind: StackKind::Quadlet,
        role: FolderRole::Stacks,
        folder: 0,
        name: "media".into(),
    };
    let without = vec!["containers".to_string()];
    assert!(read(&settings, &without, &media).is_err());
    let with = vec!["containers".to_string(), "stack_read".to_string()];
    let files = read(&settings, &with, &media).unwrap();
    assert!(files[0].text.contains("example.com/web:1"));
}

#[test]
fn security_options_say_selinux_and_rootless() {
    let options = vec![
        "name=seccomp,profile=default".to_string(),
        "name=selinux".to_string(),
        "name=rootless".to_string(),
    ];
    assert_eq!(from_security_options(Some(&options)), (Some(true), true));
    assert_eq!(
        from_security_options(Some(&["name=seccomp".to_string()])),
        (Some(false), false)
    );
    assert_eq!(from_security_options(None), (None, false));
}

fn stack(kind: StackKind, name: &str, unit: Option<&str>) -> StackSummary {
    StackSummary {
        place: StackPlace {
            kind,
            role: FolderRole::Stacks,
            folder: 0,
            name: name.into(),
        },
        writable: true,
        protected: false,
        previous: false,
        files: Vec::new(),
        units: unit
            .map(|unit| ghostship_proto::stacks::StackUnit {
                name: unit.into(),
                file: "web.container".into(),
                active: String::new(),
                sub: String::new(),
            })
            .into_iter()
            .collect(),
        containers: Vec::new(),
        warnings: Vec::new(),
    }
}

#[test]
fn containers_join_their_stacks() {
    let mut stacks = vec![
        stack(StackKind::Quadlet, "media", Some("web.service")),
        stack(StackKind::Compose, "blog", None),
    ];
    let placed = |name: &str, unit: Option<&str>, project: Option<&str>| Placed {
        working_dir: None,
        name: name.into(),
        unit: unit.map(str::to_string),
        project: project.map(str::to_string),
    };
    add_containers(
        &mut stacks,
        &[
            placed("systemd-web", Some("web.service"), None),
            placed("blog-web-1", None, Some("blog")),
            placed("shop-db-1", None, Some("shop")),
            placed("shop-web-1", None, Some("shop")),
            placed("alone", None, None),
        ],
    );
    assert_eq!(stacks[0].containers, ["systemd-web"]);
    assert_eq!(stacks[1].containers, ["blog-web-1"]);
    assert_eq!(stacks.len(), 3);
    let shop = &stacks[2];
    assert_eq!(shop.place.name, "shop");
    assert_eq!(shop.place.folder, NO_FOLDER);
    assert!(!shop.writable && shop.files.is_empty());
    assert_eq!(shop.containers, ["shop-db-1", "shop-web-1"]);
}

#[test]
fn a_kept_earlier_version_offers_undo() {
    // Found in the Task 12 real check: Undo never showed after a write.
    let data = tempfile::tempdir().unwrap();
    let mut stacks = vec![
        stack(StackKind::Quadlet, "kept", None),
        stack(StackKind::Quadlet, "fresh", None),
        StackSummary {
            writable: false,
            ..stack(StackKind::Quadlet, "theirs", None)
        },
    ];
    for name in ["kept", "theirs"] {
        let place = StackPlace {
            name: name.into(),
            ..stacks[0].place.clone()
        };
        std::fs::create_dir_all(ghostship_engine::stacks_write::previous_dir(
            data.path(),
            &place,
        ))
        .unwrap();
    }
    mark_previous(data.path(), &mut stacks);
    assert!(stacks[0].previous);
    assert!(!stacks[1].previous);
    assert!(!stacks[2].previous, "only a stack Bottleship may write");
}

#[test]
fn a_compose_project_of_the_same_name_elsewhere_is_a_clash() {
    // A compose stack named like another project would take that
    // project's containers with it on down or up --remove-orphans.
    let container = |project: &str, dir: &str| Placed {
        name: format!("{project}-web-1"),
        unit: None,
        project: Some(project.to_string()),
        working_dir: Some(dir.to_string()),
    };
    let ours = "/srv/stacks/media";
    let found = [
        container("media", ours),
        container("homepage", "/opt/homepage"),
    ];
    assert_eq!(project_clash(&found, "media", ours), None);
    assert_eq!(
        project_clash(&found, "home", ours),
        None,
        "home isn't homepage"
    );
    let elsewhere = [container("media", "/opt/media")];
    assert_eq!(
        project_clash(&elsewhere, "media", ours).as_deref(),
        Some("media")
    );
    let longer = [container("media-extra", "/opt/x")];
    assert_eq!(
        project_clash(&longer, "media", ours).as_deref(),
        Some("media-extra")
    );
    let hand_run = [Placed {
        name: "media-db-1".into(),
        unit: None,
        project: Some("media".into()),
        working_dir: None,
    }];
    assert!(project_clash(&hand_run, "media", ours).is_some());
}

#[test]
fn a_dot_env_that_cant_be_read_is_said() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(temp.path().join("blog")).unwrap();
    let env = temp.path().join("blog/.env");
    let folders = [StackFolder {
        role: FolderRole::ComposeStacks,
        index: 0,
        path: temp.path().to_path_buf(),
    }];
    let said = || {
        let mut stacks = vec![stack(StackKind::Compose, "blog", None)];
        stacks[0].place.role = FolderRole::ComposeStacks;
        mark_unread_dot_env(&folders, &mut stacks);
        stacks[0]
            .warnings
            .iter()
            .any(|warning| warning.file == ".env")
    };
    assert!(!said());
    std::os::unix::fs::symlink("../shared.env", &env).unwrap();
    assert!(said());
    assert!(LINKED_DOT_ENV.len() <= 200 && UNREAD_DOT_ENV.len() <= 200);
    std::fs::remove_file(&env).unwrap();
    std::fs::create_dir(&env).unwrap();
    assert!(!said());
}

/// An engine on a socket that gives every request this answer.
fn engine(status: u16, body: &'static str) -> (tempfile::TempDir, Docker) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("engine.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = vec![0; 4096];
            let _ = stream.read(&mut request).await;
            let answer = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
                 connection: close\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    let docker =
        Docker::connect_with_unix(&socket.to_string_lossy(), 30, bollard::API_DEFAULT_VERSION)
            .unwrap();
    (folder, docker)
}

#[tokio::test]
async fn a_project_is_gone_only_when_the_engine_lists_nothing() {
    let (_folder, docker) = engine(200, "[]");
    assert_eq!(project_gone(&docker, "blog").await, Ok(()));
    let (_folder, docker) = engine(200, r#"[{"Id":"1","Names":["/blog-db-1"]}]"#);
    let said = project_gone(&docker, "blog").await.unwrap_err();
    assert!(said.ends_with(": blog-db-1"), "{said}");
    let (_folder, docker) = engine(500, r#"{"message":"no"}"#);
    let said = project_gone(&docker, "blog").await.unwrap_err();
    assert!(said.contains("couldn't be asked"), "{said}");
}
